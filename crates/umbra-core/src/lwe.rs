//! LWE encryption over Z_q — the low-dimensional half of the blueprint's
//! RLWE/TFHE hybrid (the RLWE half is `rlwe.rs`).
//!
//! # Scheme
//!
//! * Secret: `s` in {-1, 0, 1}^n (ternary, same distribution as the RLWE
//!   secret — small secrets keep the phase computation and the noise
//!   story identical across both layers).
//! * Encrypt one bit `m`: pick a uniform random `a` in Z_q^n and a
//!   Gaussian error `e` (sigma = 3.2), and set
//!       b = <a, s> + e + delta*m   (mod q),   delta = q/2.
//!   The ciphertext is the pair (a, b): n+1 field elements for one bit.
//!   That terrible rate is the point — LWE ciphertexts are what TFHE
//!   bootstraps one bit at a time, and what an RLWE ciphertext unpacks
//!   into via sample extraction (below).
//! * Decrypt: the phase v = b - <a, s> = e + delta*m; decode by whichever
//!   of {0, delta} is closer on the circle mod q, exactly as in `rlwe`.
//!
//! # Parameters
//!
//! Same modulus as the ring layer, q = 998244353, and default dimension
//! n = 512. Justification, honestly scoped:
//! * Sharing q with the RLWE layer is not optional in this design:
//!   sample extraction moves a ciphertext between the two layers, and
//!   that only works when both live over the same field and the LWE
//!   dimension equals the ring degree (extraction uses n = N = 1024).
//! * n = 512 for standalone LWE follows the usual TFHE-style shape
//!   (small dimension, one bit per ciphertext, noise refreshed by
//!   bootstrapping rather than by a huge decoding radius). With
//!   delta = q/2 the decoding radius is q/4, so a fresh ciphertext
//!   (noise ~ sigma) and dozens of additions are nowhere near failing.
//! * A smaller dedicated modulus (e.g. 2^32 or a ~13-bit prime, as real
//!   TFHE parameter sets use for the LWE layer) would need modulus
//!   switching to interoperate with the ring layer; that is a Phase 3
//!   parameter-set question, not something to bolt on here.
//! * Teaching parameters again: no security level is claimed.
//!
//! # Noise
//!
//! Same story as `rlwe`, one dimension down: fresh noise is just `e`
//! (the <a, s> term cancels in decryption), addition adds noises,
//! scalar multiplication by k scales noise by |k|. `lwe_noise_estimate`
//! measures the real centred error against a known plaintext.
//!
//! # Sample extraction (RLWE -> LWE), and what is NOT here
//!
//! An RLWE ciphertext (a(X), b(X)) under a ternary secret s(X) hides the
//! whole message polynomial, but its *constant coefficient* is already
//! an LWE sample in disguise. Writing (a*s)_0 for the constant term of
//! the negacyclic product,
//!     (a*s)_0 = a_0*s_0 - sum_{i=1}^{N-1} a_{N-i} * s_i
//! (the minus signs are X^N = -1 folding terms of degree exactly N).
//! So with a' = (a_0, -a_{N-1}, -a_{N-2}, ..., -a_1) and s' the secret's
//! coefficient vector, b_0 = <a', s'> + e_0 + delta*m_0: the pair
//! (a', b_0) is an LWE ciphertext of the constant message bit m_0 under
//! s', with the *same* noise coefficient e_0 the RLWE ciphertext had.
//! Extraction is exact and noise-free — it costs nothing but a
//! reindexing, which is why TFHE evaluates gates on extracted LWE
//! samples and re-packs results through key switching.
//!
//! Key switching proper (LWE under s' -> LWE under a different, usually
//! smaller secret, via a gadget-decomposed switching key) landed in U4
//! and lives at the bottom of this module: extraction came first
//! because it is provable against the RLWE layer with no new key
//! material; switching is the step that introduces a real noise budget,
//! and its gadget choice is justified — and then measured — there.

use crate::modarith::{addmod, centred, mulmod, negmod, submod};
use crate::params::{LatticeParams, RlweParams};
use crate::poly::Poly;
use crate::rlwe::{RlweCiphertext, SecretKey as RlweSecretKey};
use crate::rng::Rng;

/// LWE parameters: dimension n over the same field as the ring layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LweParams {
    pub n: usize,
    pub q: u64,
    pub sigma: f64,
}

impl Default for LweParams {
    fn default() -> Self {
        Self::new(512)
    }
}

impl LweParams {
    /// Same field as `RlweParams` — extraction requires it (see module docs).
    pub const Q: u64 = RlweParams::Q;

    pub fn new(n: usize) -> Self {
        assert!(
            matches!(n, 512 | 1024),
            "Phase 1 supports LWE n in {{512, 1024}} (1024 = extraction dimension), got {n}"
        );
        Self {
            n,
            q: Self::Q,
            sigma: 3.2,
        }
    }

    /// Message encoding scale, delta = q/2 for a single bit.
    pub fn delta(&self) -> u64 {
        self.q / 2
    }

    /// The LWE trust-boundary check, mirroring `RlweParams::validate`.
    /// The fields are pub, so a struct literal bypasses `new` entirely;
    /// every public entry point in this module re-checks here rather
    /// than run on parameters the layer cannot support. Probe-verified
    /// on main (UMBRA-LWE-1): a literal `n = 3` parameter set and a
    /// literal foreign modulus `q = 101` both encrypted and decrypted
    /// round-trip cleanly, silently — the dimension set and the shared
    /// field are load-bearing (extraction requires q to be the ring
    /// layer's field and n to be a supported dimension), so a
    /// self-consistent foreign instance is a wrong instance, not a
    /// legitimate one.
    pub fn validate(&self) {
        assert!(
            matches!(self.n, 512 | 1024),
            "LWE dimension must be 512 or 1024 (Phase 1 supports {{512, 1024}}; 1024 = extraction dimension), got {}",
            self.n
        );
        assert_eq!(
            self.q,
            Self::Q,
            "LWE modulus must be the shared field q = {} (extraction requires it), got {}",
            Self::Q,
            self.q
        );
        assert!(
            self.sigma.is_finite() && self.sigma > 0.0,
            "sigma must be finite and positive, got {}",
            self.sigma
        );
    }
}

/// Whole-secret gate for the LWE layer: the secret's length must be
/// the parameter dimension and every coefficient must be ternary.
/// `LweSecretKey`'s field is pub, so a literal-built secret bypasses
/// `lwe_keygen`; probe-verified on main, a secret of 512 copies of
/// 1000 encrypted and decrypted round-trip cleanly (the phase cancels
/// exactly at any secret value), silently voiding the ternary-secret
/// noise and security story every figure in this module assumes.
fn check_secret(params: &LweParams, sk: &LweSecretKey) {
    params.validate();
    assert_eq!(
        sk.s.len(),
        params.n,
        "LWE secret dimension {} != parameter dimension {}",
        sk.s.len(),
        params.n
    );
    assert!(
        sk.s.iter().all(|&s| (-1..=1).contains(&s)),
        "LWE secret must be ternary (-1/0/1)"
    );
}

/// Whole-ciphertext gate for the LWE layer: dimension must be the
/// parameter dimension and every component a residue mod q.
/// `LweCiphertext`'s fields are pub; probe-verified on main, a
/// dimension-3 ciphertext under dimension-512 parameters produced a
/// phase and a decrypted bit, `lwe_add` / `lwe_scalar_mul` returned
/// foreign-dimension ciphertexts, and a coefficient `a_i = q` was
/// silently reduced to 0 by the fully-reducing `mulmod` — none of it
/// named. (`b >= q` died only incidentally, inside `submod`.)
fn check_ciphertext(params: &LweParams, ct: &LweCiphertext) {
    assert_eq!(
        ct.a.len(),
        params.n,
        "LWE ciphertext dimension {} != parameter dimension {}",
        ct.a.len(),
        params.n
    );
    assert!(
        ct.b < params.q && ct.a.iter().all(|&x| x < params.q),
        "LWE ciphertext components must be residues mod q ({})",
        params.q
    );
}

/// Ternary secret, stored signed (-1/0/1) — unlike the ring secret,
/// which is stored as a polynomial of residues.
#[derive(Clone, Debug)]
pub struct LweSecretKey {
    pub s: Vec<i64>,
}

/// One LWE ciphertext: (a, b) with b = <a, s> + e + delta*m (mod q).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LweCiphertext {
    pub a: Vec<u64>,
    pub b: u64,
}

pub fn lwe_keygen(params: &LweParams, rng: &mut Rng) -> LweSecretKey {
    params.validate();
    LweSecretKey {
        s: (0..params.n).map(|_| rng.ternary()).collect(),
    }
}

fn signed_mod(x: i64, q: u64) -> u64 {
    if x < 0 {
        (q as i64 + x) as u64
    } else {
        x as u64
    }
}

/// <a, s> mod q, with s signed.
fn inner_phase(a: &[u64], s: &[i64], q: u64) -> u64 {
    assert_eq!(a.len(), s.len(), "dimension mismatch");
    let mut acc = 0u64;
    for (&ai, &si) in a.iter().zip(s) {
        if si == 0 || ai == 0 {
            continue;
        }
        let term = mulmod(ai, signed_mod(si, q), q);
        acc = addmod(acc, term, q);
    }
    acc
}

/// Encrypt a raw field value: b = <a, s> + e + value (mod q). This is
/// the primitive key switching is built from — a switching key is a set
/// of encryptions of known values (s'_i * B^j), not of bits, so it needs
/// an offset that is not scaled by delta. `lwe_encrypt` is this function
/// at value = delta * bit.
pub fn lwe_encrypt_value(
    params: &LweParams,
    sk: &LweSecretKey,
    value: u64,
    rng: &mut Rng,
) -> LweCiphertext {
    check_secret(params, sk);
    assert!(value < params.q, "value must be a field element");
    let a: Vec<u64> = (0..params.n).map(|_| rng.uniform_mod(params.q)).collect();
    let e = rng.gaussian(params.sigma);
    let b = addmod(
        addmod(inner_phase(&a, &sk.s, params.q), signed_mod(e, params.q), params.q),
        value,
        params.q,
    );
    LweCiphertext { a, b }
}

/// Encrypt a single bit.
pub fn lwe_encrypt(params: &LweParams, sk: &LweSecretKey, bit: u8, rng: &mut Rng) -> LweCiphertext {
    assert!(bit <= 1, "LWE layer encrypts one bit, got {bit}");
    let value = if bit == 1 { params.delta() } else { 0 };
    lwe_encrypt_value(params, sk, value, rng)
}

/// Phase v = b - <a, s> = e + delta*m (still encoded).
pub fn lwe_phase(params: &LweParams, sk: &LweSecretKey, ct: &LweCiphertext) -> u64 {
    check_secret(params, sk);
    check_ciphertext(params, ct);
    submod(ct.b, inner_phase(&ct.a, &sk.s, params.q), params.q)
}

fn decode_bit(coeff: u64, q: u64, delta: u64) -> u8 {
    // Circular distance to 0 vs to delta (same decoding as the RLWE layer).
    let d0 = coeff.min(q - coeff);
    let diff = if coeff >= delta {
        coeff - delta
    } else {
        delta - coeff
    };
    let d1 = diff.min(q - diff);
    if d0 <= d1 {
        0
    } else {
        1
    }
}

/// Decrypt to the message bit.
pub fn lwe_decrypt(params: &LweParams, sk: &LweSecretKey, ct: &LweCiphertext) -> u8 {
    decode_bit(lwe_phase(params, sk, ct), params.q, params.delta())
}

/// Centred noise magnitude, given the *known* plaintext bit. Same
/// diagnostic caveat as `rlwe::noise_estimate`: a real decryptor does
/// not know the plaintext, so noise must be budgeted in advance.
pub fn lwe_noise_estimate(
    params: &LweParams,
    sk: &LweSecretKey,
    ct: &LweCiphertext,
    known_bit: u8,
) -> u64 {
    let v = lwe_phase(params, sk, ct);
    let noise = if known_bit == 1 {
        submod(v, params.delta(), params.q)
    } else {
        v
    };
    centred(noise, params.q).unsigned_abs()
}

/// Homomorphic addition of two LWE ciphertexts under the same key.
/// Plaintext bits add mod 2 (with the same ±1 odd-q slack as the RLWE
/// layer where both bits are 1: 2*delta = q-1 ≡ -1, decoding to 0);
/// noises add.
pub fn lwe_add(params: &LweParams, x: &LweCiphertext, y: &LweCiphertext) -> LweCiphertext {
    params.validate();
    check_ciphertext(params, x);
    check_ciphertext(params, y);
    LweCiphertext {
        a: x.a
            .iter()
            .zip(&y.a)
            .map(|(&u, &v)| addmod(u, v, params.q))
            .collect(),
        b: addmod(x.b, y.b, params.q),
    }
}

/// Homomorphic plaintext scalar multiplication. Noise scales by |k|;
/// the bit scales by k mod 2.
pub fn lwe_scalar_mul(params: &LweParams, x: &LweCiphertext, k: i64) -> LweCiphertext {
    params.validate();
    check_ciphertext(params, x);
    let kk = signed_mod(k, params.q);
    LweCiphertext {
        a: x.a.iter().map(|&u| mulmod(u, kk, params.q)).collect(),
        b: mulmod(x.b, kk, params.q),
    }
}

/// Sample extraction: pull the constant coefficient of an RLWE
/// ciphertext out as an LWE ciphertext (see module docs for the
/// derivation). Returns the LWE parameters (n = ring degree), the
/// extracted secret (the RLWE secret's coefficients, signed), and the
/// extracted ciphertext, which encrypts the RLWE message's constant
/// bit under that secret with the RLWE ciphertext's own e_0 noise.
pub fn extract_lwe_sample(
    rlwe_params: &RlweParams,
    rlwe_sk: &RlweSecretKey,
    ct: &RlweCiphertext,
) -> (LweParams, LweSecretKey, LweCiphertext) {
    let n = rlwe_params.n();
    let q = rlwe_params.q();
    assert!(
        crate::rlwe::params_match(ct, rlwe_params),
        "extraction: ciphertext params_id {:#x} does not match params set {:#x}",
        ct.params_id,
        rlwe_params.set_id()
    );
    assert_eq!(ct.a.len(), n);
    let params = LweParams::new(n);
    // s' is the ring secret read as a signed coefficient vector.
    let s: Vec<i64> = rlwe_sk.s.iter().map(|&c| centred(c, q)).collect();
    let lwe_ct = extract_lwe_ciphertext(ct);
    (params, LweSecretKey { s }, lwe_ct)
}

/// Ciphertext-only half of sample extraction: reindex an RLWE
/// ciphertext's `a` polynomial and take b_0 (see `extract_lwe_sample`
/// for the derivation). An evaluator who does not hold the ring secret
/// — the PBS path in `pbs.rs` — uses this; the secret-side derivation
/// of the extracted key stays in `extract_lwe_sample`.
pub fn extract_lwe_ciphertext(ct: &RlweCiphertext) -> LweCiphertext {
    let n = ct.a.len();
    let q = ct.a.q();
    // Extraction reindexes a under a's q and reads b[0] as a residue
    // mod that same q. The two polys' shapes are otherwise never
    // compared (no Poly op runs here), so a literal-built ciphertext
    // whose b has a different length or modulus would be silently
    // mis-extracted. Gate the pair up front.
    assert_eq!(
        ct.b.len(),
        n,
        "extraction: ciphertext b dimension {} != a dimension {n}",
        ct.b.len()
    );
    assert_eq!(
        ct.b.q(),
        q,
        "extraction: ciphertext b modulus {} != a modulus {q}",
        ct.b.q()
    );
    // a'_0 = a_0; a'_i = -a_{N-i} for i >= 1 (the X^N = -1 fold).
    let mut a = vec![0u64; n];
    a[0] = ct.a[0];
    for i in 1..n {
        a[i] = negmod(ct.a[n - i], q);
    }
    LweCiphertext { a, b: ct.b[0] }
}

/// Re-export helper so callers can build an RLWE message polynomial
/// without reaching into the packer themselves.
pub fn constant_bit_poly(params: &RlweParams, bit: u8) -> Poly {
    let mut coeffs = vec![0u64; params.n()];
    coeffs[0] = bit as u64;
    Poly::new(coeffs, params.q())
}

// ---------------------------------------------------------------------------
// Key switching (U4): LWE under one secret -> LWE under another.
// ---------------------------------------------------------------------------

/// Gadget parameters for key switching: base B and level count l, with
/// B^l >= q so every field element decomposes exactly.
///
/// Default choice (B = 2^10, l = 3), with the arithmetic stated in the
/// open — noise is the scarce resource in a bootstrapping chain, so the
/// gadget is chosen for noise first and key size second:
/// * Coverage: B^l = 2^30 = 1,073,741,824 >= q = 998,244,353. Exact.
/// * Switch noise: the switched ciphertext's added noise is
///   sum_{i,j} d_ij * e_ij over n_in * l = 1024 * 3 = 3,072 terms, with
///   digits d ~ U[0, B) (E[d^2] ~ B^2/3 ~ 3.5e5) and fresh errors
///   e ~ sigma = 3.2 (variance ~ 10.24). Predicted added-noise standard
///   deviation: sqrt(3072 * 3.5e5 * 10.24) ~ 1.05e5, against a decoding
///   budget of q/4 ~ 2.5e8 — about 0.04% of budget per switch.
/// * The alternative (B = 2^15, l = 2) halves the key but predicts
///   ~2.7e6 added noise (26x worse). Key size at the chosen point:
///   3,072 target-dimension ciphertexts ~ 12.6 MB as u64 vectors —
///   acceptable for a reference implementation.
/// The U4 evidence doc reports the *measured* noise next to this
/// prediction; the prediction is a claim the tests check, not a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GadgetParams {
    pub base: u64,
    pub levels: usize,
}

impl Default for GadgetParams {
    fn default() -> Self {
        Self {
            base: 1024,
            levels: 3,
        }
    }
}

impl GadgetParams {
    pub fn new(base: u64, levels: usize, q: u64) -> Self {
        assert!(base >= 2 && levels >= 1, "gadget needs base >= 2, levels >= 1");
        let mut cover = 1u128;
        for _ in 0..levels {
            cover *= base as u128;
        }
        assert!(cover >= q as u128, "B^levels must cover q for exact decomposition");
        Self { base, levels }
    }
}

/// Base-B decomposition of a field element: returns `levels` digits
/// d_0..d_{l-1}, each < B, with sum_j d_j * B^j == x (exactly, since
/// x < q <= B^levels).
///
/// Panics if `x >= B^levels`: exactness is a correctness contract, not a
/// debug hint. `GadgetParams::new` checks coverage against q, but the
/// fields are public, so a struct-literal gadget can bypass that check —
/// this assert is the release-active backstop at the one choke point
/// every decomposition (key switching, the RGSW external product,
/// `decompose_poly`) flows through. Failing loudly here beats silently
/// dropping the high digits and corrupting the ciphertext downstream.
pub fn gadget_decompose(x: u64, gadget: &GadgetParams) -> Vec<u64> {
    let mut digits = Vec::with_capacity(gadget.levels);
    let mut rest = x;
    for _ in 0..gadget.levels {
        digits.push(rest % gadget.base);
        rest /= gadget.base;
    }
    assert_eq!(rest, 0, "decomposition must be exact: B^levels >= q > x");
    digits
}

/// A key-switching key: for each source-secret coefficient s'_i and each
/// gadget level j, an LWE encryption under the *target* secret of the
/// raw value s'_i * B^j. Entries are indexed [i][j].
#[derive(Clone, Debug)]
pub struct KeySwitchKey {
    pub entries: Vec<Vec<LweCiphertext>>,
    pub gadget: GadgetParams,
    /// Dimension of the source secret (length of the input `a` vector).
    pub n_in: usize,
    /// Dimension of the target secret (length of the output `a` vector).
    pub n_out: usize,
}

/// Generate a key-switching key from `source_sk` to `target_sk`.
/// The source secret's coefficients are ternary (-1/0/1), so each
/// encrypted value s'_i * B^j is 0 or +-B^j (mod q).
pub fn key_switch_keygen(
    source_sk: &LweSecretKey,
    target_params: &LweParams,
    target_sk: &LweSecretKey,
    gadget: &GadgetParams,
    rng: &mut Rng,
) -> KeySwitchKey {
    target_params.validate();
    // The source secret has no parameter set of its own (its length
    // defines n_in), but the ternary contract is the same: keygen
    // encrypts s'_i * B^j on the assumption s'_i is -1/0/1, and a
    // literal-built non-ternary source would silently mint key
    // material for a different secret than the header claims.
    assert!(
        source_sk.s.iter().all(|&s| (-1..=1).contains(&s)),
        "key-switch source secret must be ternary (-1/0/1)"
    );
    check_secret(target_params, target_sk);
    let q = target_params.q;
    let mut power = 1u64;
    let mut powers = Vec::with_capacity(gadget.levels);
    for _ in 0..gadget.levels {
        powers.push(power);
        power = mulmod(power, gadget.base, q);
    }
    let entries = source_sk
        .s
        .iter()
        .map(|&si| {
            powers
                .iter()
                .map(|&bj| {
                    let value = mulmod(signed_mod(si, q), bj, q);
                    lwe_encrypt_value(target_params, target_sk, value, rng)
                })
                .collect()
        })
        .collect();
    KeySwitchKey {
        entries,
        gadget: *gadget,
        n_in: source_sk.s.len(),
        n_out: target_params.n,
    }
}

/// Switch `ct` (under the source secret) to a ciphertext under the
/// target secret with the same plaintext and phase, up to the added
/// switching noise analysed in [`GadgetParams`]:
///   ct_out = (0, b) - sum_i sum_j d_ij * KSK[i][j],
/// where d_ij are the gadget digits of a_i. The phase is preserved
/// because sum_j d_ij * B^j = a_i, so the digit-weighted key material
/// reconstructs exactly <a, s'> against the target secret.
/// Whole-key shape gate for a key-switching key. `KeySwitchKey`'s
/// fields are public, so a literal-built or mutated key can disagree
/// with its own `n_in` / `n_out` / `gadget` header; the switch loop
/// below touches entries lazily (a zero `a_i` or a zero digit skips
/// its entry entirely), so without this up-front check a malformed
/// entry at a skipped position is silently accepted, and one at a
/// touched position surfaces only as an incidental index/dimension
/// panic mid-computation. Same pattern as the whole-BSK gate in
/// `pbs::blind_rotate`.
fn check_ksk_shape(ksk: &KeySwitchKey) {
    assert_eq!(
        ksk.entries.len(),
        ksk.n_in,
        "key-switch key: {} entry rows, expected n_in = {}",
        ksk.entries.len(),
        ksk.n_in
    );
    for (i, row) in ksk.entries.iter().enumerate() {
        assert_eq!(
            row.len(),
            ksk.gadget.levels,
            "key-switch key: row {i} has {} entries, expected gadget levels = {}",
            row.len(),
            ksk.gadget.levels
        );
        for (j, entry) in row.iter().enumerate() {
            assert_eq!(
                entry.a.len(),
                ksk.n_out,
                "key-switch key: entry [{i}][{j}] has dimension {}, expected n_out = {}",
                entry.a.len(),
                ksk.n_out
            );
        }
    }
}

pub fn key_switch(
    target_params: &LweParams,
    ksk: &KeySwitchKey,
    ct: &LweCiphertext,
) -> LweCiphertext {
    target_params.validate();
    assert_eq!(ct.a.len(), ksk.n_in, "ciphertext dimension != key source dimension");
    assert_eq!(target_params.n, ksk.n_out, "params dimension != key target dimension");
    // The input ciphertext's dimension is the *source* dimension, so
    // check_ciphertext (which judges against target_params) does not
    // apply; its residues are judged here instead — gadget_decompose
    // would otherwise decompose a non-residue a_i >= q as written,
    // silently switching a different value than the residue class.
    assert!(
        ct.b < target_params.q && ct.a.iter().all(|&x| x < target_params.q),
        "key-switch input components must be residues mod q ({})",
        target_params.q
    );
    check_ksk_shape(ksk);
    let mut acc = LweCiphertext {
        a: vec![0u64; ksk.n_out],
        b: ct.b,
    };
    for (i, &ai) in ct.a.iter().enumerate() {
        if ai == 0 {
            continue;
        }
        let digits = gadget_decompose(ai, &ksk.gadget);
        for (j, &d) in digits.iter().enumerate() {
            if d == 0 {
                continue;
            }
            let term = lwe_scalar_mul(target_params, &ksk.entries[i][j], -(d as i64));
            acc = lwe_add(target_params, &acc, &term);
        }
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ntt::CpuNtt;
    use crate::rlwe;

    const SEED: u64 = 0x00DB_1ADE_0000_0002;

    fn setup() -> (LweParams, LweSecretKey, Rng) {
        let params = LweParams::default();
        let mut rng = Rng::from_seed(SEED);
        let sk = lwe_keygen(&params, &mut rng);
        (params, sk, rng)
    }

    // --- Unvalidated LWE input class (UMBRA-LWE-1) ---
    // LweParams / LweSecretKey / LweCiphertext all have pub fields, so
    // every value below is constructible through the public API. Each
    // case was probe-verified silent on main before the gate (the
    // probe's exact outputs are in the PR evidence): the values are
    // self-consistent, so round-trips passed — the contracts they
    // break (supported dimension, shared field, ternary secret,
    // residue components) are what the gates now name.

    #[test]
    #[should_panic(expected = "LWE dimension must be 512 or 1024")]
    fn lwe_rejects_literal_unsupported_dimension_params() {
        let params = LweParams { n: 3, q: LweParams::Q, sigma: 3.2 };
        let mut rng = Rng::from_seed(SEED);
        let _ = lwe_keygen(&params, &mut rng);
    }

    #[test]
    #[should_panic(expected = "LWE modulus must be the shared field")]
    fn lwe_rejects_literal_foreign_modulus_params() {
        let params = LweParams { n: 512, q: 101, sigma: 3.2 };
        let sk = LweSecretKey { s: vec![1; 512] };
        let mut rng = Rng::from_seed(SEED);
        let _ = lwe_encrypt(&params, &sk, 1, &mut rng);
    }

    #[test]
    #[should_panic(expected = "LWE secret must be ternary")]
    fn lwe_rejects_nonternary_secret() {
        let (params, _, mut rng) = setup();
        let big = LweSecretKey { s: vec![1000; 512] };
        let _ = lwe_encrypt(&params, &big, 1, &mut rng);
    }

    #[test]
    #[should_panic(expected = "LWE secret dimension")]
    fn lwe_rejects_short_secret() {
        let (params, _, mut rng) = setup();
        let short = LweSecretKey { s: vec![1, 0, -1] };
        let _ = lwe_encrypt(&params, &short, 1, &mut rng);
    }

    #[test]
    #[should_panic(expected = "LWE ciphertext dimension")]
    fn lwe_phase_rejects_foreign_dimension_ciphertext() {
        // Before the gate, a dimension-3 ciphertext paired with a
        // dimension-3 secret produced a phase under dimension-512
        // parameters; here the full-length secret passes its gate so
        // the ciphertext gate is the one that fires.
        let (params, sk, _) = setup();
        let ct = LweCiphertext { a: vec![5, 6, 7], b: 12345 };
        let _ = lwe_phase(&params, &sk, &ct);
    }

    #[test]
    #[should_panic(expected = "LWE ciphertext dimension")]
    fn lwe_scalar_mul_rejects_foreign_dimension_ciphertext() {
        let (params, _, _) = setup();
        let ct = LweCiphertext { a: vec![1; 7], b: 9 };
        let _ = lwe_scalar_mul(&params, &ct, 3);
    }

    #[test]
    #[should_panic(expected = "LWE ciphertext dimension")]
    fn lwe_add_rejects_foreign_dimension_ciphertexts() {
        let (params, _, _) = setup();
        let ct = LweCiphertext { a: vec![5, 6, 7], b: 12345 };
        let _ = lwe_add(&params, &ct, &ct);
    }

    #[test]
    #[should_panic(expected = "residues mod q")]
    fn lwe_phase_rejects_nonresidue_ciphertext() {
        let (params, sk, _) = setup();
        let mut a = vec![0u64; 512];
        a[0] = LweParams::Q; // a_0 = q silently aliased to 0 before the gate
        let ct = LweCiphertext { a, b: 0 };
        let _ = lwe_phase(&params, &sk, &ct);
    }

    #[test]
    #[should_panic(expected = "key-switch source secret must be ternary")]
    fn key_switch_keygen_rejects_nonternary_source_secret() {
        let (params, sk, mut rng) = setup();
        let source = LweSecretKey { s: vec![7; 512] };
        let gadget = GadgetParams::default();
        let _ = key_switch_keygen(&source, &params, &sk, &gadget, &mut rng);
    }

    #[test]
    fn lwe_encrypt_decrypt_roundtrip_many_trials() {
        let (params, sk, mut rng) = setup();
        assert_eq!(params.n, 512);
        for trial in 0..50 {
            let bit = rng.next_below(2) as u8;
            let ct = lwe_encrypt(&params, &sk, bit, &mut rng);
            assert_eq!(lwe_decrypt(&params, &sk, &ct), bit, "trial {trial}");
        }
    }

    #[test]
    fn lwe_add_decrypts_to_xor_and_noise_grows() {
        let (params, sk, mut rng) = setup();
        let budget = params.q / 4;
        for _ in 0..20 {
            let m1 = rng.next_below(2) as u8;
            let m2 = rng.next_below(2) as u8;
            let c1 = lwe_encrypt(&params, &sk, m1, &mut rng);
            let c2 = lwe_encrypt(&params, &sk, m2, &mut rng);
            let sum = lwe_add(&params, &c1, &c2);
            assert_eq!(lwe_decrypt(&params, &sk, &sum), m1 ^ m2);
            let n_fresh = lwe_noise_estimate(&params, &sk, &c1, m1);
            let n_sum = lwe_noise_estimate(&params, &sk, &sum, m1 ^ m2);
            // A single LWE sample's fresh noise may be exactly 0 (one
            // Gaussian draw can round to 0); the budget is the real bound.
            assert!(n_fresh < budget);
            assert!(n_sum < budget, "sum noise {n_sum} vs budget {budget}");
        }
    }

    #[test]
    fn lwe_scalar_mul_odd_and_even() {
        let (params, sk, mut rng) = setup();
        for _ in 0..20 {
            let bit = rng.next_below(2) as u8;
            let ct = lwe_encrypt(&params, &sk, bit, &mut rng);
            let out3 = lwe_decrypt(&params, &sk, &lwe_scalar_mul(&params, &ct, 3));
            assert_eq!(out3, bit, "x3 must preserve the bit");
            let out2 = lwe_decrypt(&params, &sk, &lwe_scalar_mul(&params, &ct, 2));
            assert_eq!(out2, 0, "x2 must give 0");
            let n1 = lwe_noise_estimate(&params, &sk, &ct, bit);
            let n3 = lwe_noise_estimate(&params, &sk, &lwe_scalar_mul(&params, &ct, 3), bit);
            assert!(n3 >= n1, "scalar mul must not reduce noise");
        }
    }

    #[test]
    fn extraction_recovers_the_constant_bit() {
        // Encrypt a full RLWE message polynomial, extract the constant
        // term as an LWE sample, and check it decrypts to the same bit
        // the RLWE decryption reports for coefficient 0.
        let rlwe_params = RlweParams::new(1024);
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xE57A);
        let rlwe_sk = rlwe::keygen(&rlwe_params, &mut rng);
        for trial in 0..10 {
            let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
            let ct = rlwe::encrypt(&rlwe_params, &backend, &rlwe_sk, &msg, &mut rng);
            let (lwe_params, lwe_sk, lwe_ct) = extract_lwe_sample(&rlwe_params, &rlwe_sk, &ct);
            assert_eq!(lwe_params.n, 1024);
            let via_lwe = lwe_decrypt(&lwe_params, &lwe_sk, &lwe_ct);
            let via_rlwe = rlwe::decrypt(&rlwe_params, &backend, &rlwe_sk, &ct);
            assert_eq!(via_lwe, msg[0], "trial {trial}: extracted bit");
            assert_eq!(via_lwe, via_rlwe[0], "trial {trial}: layers disagree");
            // Extraction adds no noise: the extracted sample's noise is
            // exactly the RLWE ciphertext's constant-coefficient noise.
            let n_lwe = lwe_noise_estimate(&lwe_params, &lwe_sk, &lwe_ct, msg[0]);
            assert!(n_lwe < rlwe_params.q / 4);
        }
    }

    #[test]
    fn gadget_decompose_reconstructs_exactly() {
        let gadget = GadgetParams::default();
        let q = LweParams::Q;
        let mut rng = Rng::from_seed(SEED ^ 0x6AD6);
        for _ in 0..200 {
            let x = rng.uniform_mod(q);
            let digits = gadget_decompose(x, &gadget);
            assert_eq!(digits.len(), gadget.levels);
            let mut back = 0u64;
            let mut power = 1u64;
            for &d in &digits {
                assert!(d < gadget.base, "digit {d} out of range");
                back = addmod(back, mulmod(d, power, q), q);
                power = mulmod(power, gadget.base, q);
            }
            assert_eq!(back, x, "decomposition must reconstruct x exactly");
        }
        // Boundary: q - 1 is the largest value that must decompose.
        let digits = gadget_decompose(q - 1, &gadget);
        let mut back = 0u64;
        let mut power = 1u64;
        for &d in &digits {
            back = addmod(back, mulmod(d, power, q), q);
            power = mulmod(power, gadget.base, q);
        }
        assert_eq!(back, q - 1);
    }

    #[test]
    #[should_panic(expected = "decomposition must be exact")]
    fn gadget_decompose_rejects_value_beyond_coverage() {
        // Struct-literal construction bypasses GadgetParams::new's coverage
        // check: base^levels = 2^4 = 16 cannot represent 100. The exactness
        // contract must fail loudly in every build mode — a debug-only
        // guard would let a release build silently drop the high digits
        // and corrupt every key-switch / external product using them.
        let gadget = GadgetParams { base: 2, levels: 4 };
        let _ = gadget_decompose(100, &gadget);
    }

    /// Source (extraction dimension 1024) -> target (512) switch setup.
    fn switch_setup() -> (LweParams, LweSecretKey, LweParams, LweSecretKey, KeySwitchKey, Rng) {
        let mut rng = Rng::from_seed(SEED ^ 0x5717);
        let src_params = LweParams::new(1024);
        let src_sk = lwe_keygen(&src_params, &mut rng);
        let tgt_params = LweParams::new(512);
        let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
        let ksk = key_switch_keygen(&src_sk, &tgt_params, &tgt_sk, &GadgetParams::default(), &mut rng);
        (src_params, src_sk, tgt_params, tgt_sk, ksk, rng)
    }

    #[test]
    fn key_switch_roundtrip_1024_to_512() {
        let (src_params, src_sk, tgt_params, tgt_sk, ksk, mut rng) = switch_setup();
        assert_eq!(ksk.n_in, 1024);
        assert_eq!(ksk.n_out, 512);
        for trial in 0..25 {
            for bit in [0u8, 1u8] {
                let ct = lwe_encrypt(&src_params, &src_sk, bit, &mut rng);
                let switched = key_switch(&tgt_params, &ksk, &ct);
                assert_eq!(switched.a.len(), 512);
                assert_eq!(
                    lwe_decrypt(&tgt_params, &tgt_sk, &switched),
                    bit,
                    "trial {trial} bit {bit}"
                );
            }
        }
    }

    #[test]
    fn key_switch_noise_growth_matches_prediction_band() {
        // Prediction (GadgetParams docs): added-noise std ~ 1.05e5.
        // Seeded, so this is deterministic: the observed median must sit
        // within [0.1x, 10x] of the prediction and far inside the q/4
        // decoding budget — a wrong power, a doubled term, or a missing
        // level lands orders of magnitude away and fails here.
        let (src_params, src_sk, tgt_params, tgt_sk, ksk, mut rng) = switch_setup();
        let budget = tgt_params.q / 4;
        let mut after: Vec<u64> = Vec::new();
        for _ in 0..40 {
            let bit = rng.next_below(2) as u8;
            let ct = lwe_encrypt(&src_params, &src_sk, bit, &mut rng);
            let n_before = lwe_noise_estimate(&src_params, &src_sk, &ct, bit);
            assert!(n_before < 1000, "fresh noise should be ~sigma, got {n_before}");
            let switched = key_switch(&tgt_params, &ksk, &ct);
            let n_after = lwe_noise_estimate(&tgt_params, &tgt_sk, &switched, bit);
            assert!(n_after > n_before, "switching must add noise");
            assert!(n_after < budget, "switched noise {n_after} vs budget {budget}");
            after.push(n_after);
        }
        after.sort_unstable();
        let median = after[after.len() / 2];
        assert!(
            (10_000..1_000_000).contains(&median),
            "median switched noise {median} outside the predicted band [1e4, 1e6]"
        );
    }

    #[test]
    fn extraction_then_key_switch_chain() {
        // The PBS on-ramp: RLWE encrypt -> extract (n = 1024) -> switch
        // (n = 512) -> decrypt == the RLWE message's constant bit.
        let rlwe_params = RlweParams::new(1024);
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xCA1A);
        let rlwe_sk = rlwe::keygen(&rlwe_params, &mut rng);
        let tgt_params = LweParams::new(512);
        let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
        // The switching key's source secret is the extracted secret —
        // derived from the RLWE key exactly as extract_lwe_sample does.
        let probe_ct = rlwe::encrypt(&rlwe_params, &backend, &rlwe_sk, &[0u8; 8], &mut rng);
        let (_, extracted_sk, _) = extract_lwe_sample(&rlwe_params, &rlwe_sk, &probe_ct);
        let ksk = key_switch_keygen(
            &extracted_sk,
            &tgt_params,
            &tgt_sk,
            &GadgetParams::default(),
            &mut rng,
        );
        for trial in 0..10 {
            let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
            let ct = rlwe::encrypt(&rlwe_params, &backend, &rlwe_sk, &msg, &mut rng);
            let (_, _, lwe_ct) = extract_lwe_sample(&rlwe_params, &rlwe_sk, &ct);
            let switched = key_switch(&tgt_params, &ksk, &lwe_ct);
            assert_eq!(
                lwe_decrypt(&tgt_params, &tgt_sk, &switched),
                msg[0],
                "trial {trial}: extract -> switch chain lost the bit"
            );
        }
    }

    #[test]
    #[should_panic(expected = "key-switch key")]
    fn key_switch_rejects_ksk_with_short_row_at_skipped_index() {
        // Corrupt the LAST row of the KSK (drop one gadget level), then
        // switch a ciphertext whose last a coefficient is 0: the lazy
        // per-digit loop never touches that row, so without an up-front
        // shape gate the malformed key is silently accepted.
        let (src_params, src_sk, tgt_params, _tgt_sk, mut ksk, mut rng) = switch_setup();
        ksk.entries.last_mut().unwrap().pop();
        let mut ct = lwe_encrypt(&src_params, &src_sk, 1, &mut rng);
        let last = ct.a.len() - 1;
        ct.a[last] = 0;
        let _ = key_switch(&tgt_params, &ksk, &ct);
    }

    #[test]
    #[should_panic(expected = "key-switch key")]
    fn key_switch_rejects_ksk_entry_with_wrong_dimension() {
        // Truncate one entry ciphertext's a vector; a ct whose digits
        // never select that entry must still be rejected at the gate.
        let (src_params, src_sk, tgt_params, _tgt_sk, mut ksk, mut rng) = switch_setup();
        ksk.entries[0][0].a.pop();
        let mut ct = lwe_encrypt(&src_params, &src_sk, 0, &mut rng);
        ct.a[0] = 0;
        let _ = key_switch(&tgt_params, &ksk, &ct);
    }

    #[test]
    #[should_panic(expected = "extraction")]
    fn extraction_rejects_b_with_mismatched_modulus() {
        // Literal-built RLWE ciphertext: a and b polys over different
        // moduli. Extraction reindexes under a's q; b[0] is a residue
        // mod b's q, so the extracted sample is silently meaningless
        // unless the shape/modulus gate rejects it.
        let q = RlweParams::Q;
        let ct = RlweCiphertext {
            a: Poly::new(vec![1, 2, 3, 4], q),
            b: Poly::new(vec![5, 6, 7, 8], 1_000_000_007),
            params_id: 0,
        };
        let _ = extract_lwe_ciphertext(&ct);
    }

    #[test]
    #[should_panic(expected = "extraction")]
    fn extraction_rejects_b_with_mismatched_length() {
        let q = RlweParams::Q;
        let ct = RlweCiphertext {
            a: Poly::new(vec![1, 2, 3, 4], q),
            b: Poly::new(vec![5, 6], q),
            params_id: 0,
        };
        let _ = extract_lwe_ciphertext(&ct);
    }

    #[test]
    fn extraction_of_constant_only_message() {
        // A message that is a single constant bit and nothing else:
        // the extracted LWE ciphertext must carry exactly that bit.
        let rlwe_params = RlweParams::new(1024);
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xC0FFEE);
        let rlwe_sk = rlwe::keygen(&rlwe_params, &mut rng);
        for bit in [0u8, 1u8] {
            let msg_poly = constant_bit_poly(&rlwe_params, bit);
            let ct = rlwe::encrypt_poly(&rlwe_params, &backend, &rlwe_sk, &msg_poly, &mut rng);
            let (lwe_params, lwe_sk, lwe_ct) = extract_lwe_sample(&rlwe_params, &rlwe_sk, &ct);
            assert_eq!(lwe_decrypt(&lwe_params, &lwe_sk, &lwe_ct), bit);
        }
    }
}
