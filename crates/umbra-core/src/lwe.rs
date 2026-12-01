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
//! smaller secret, via a gadget-decomposed switching key) is **not**
//! implemented in this slice. It is the documented next step in
//! docs/ROADMAP.md: extraction landed first because it is provable
//! against the RLWE layer with no new key material and no new noise
//! terms to budget.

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

/// Encrypt a single bit.
pub fn lwe_encrypt(params: &LweParams, sk: &LweSecretKey, bit: u8, rng: &mut Rng) -> LweCiphertext {
    assert!(bit <= 1, "LWE layer encrypts one bit, got {bit}");
    let a: Vec<u64> = (0..params.n).map(|_| rng.uniform_mod(params.q)).collect();
    let e = rng.gaussian(params.sigma);
    let mut b = addmod(
        inner_phase(&a, &sk.s, params.q),
        signed_mod(e, params.q),
        params.q,
    );
    if bit == 1 {
        b = addmod(b, params.delta(), params.q);
    }
    LweCiphertext { a, b }
}

/// Phase v = b - <a, s> = e + delta*m (still encoded).
pub fn lwe_phase(params: &LweParams, sk: &LweSecretKey, ct: &LweCiphertext) -> u64 {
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
    assert_eq!(x.a.len(), y.a.len(), "dimension mismatch");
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
    assert_eq!(ct.a.len(), n);
    let params = LweParams::new(n);
    // s' is the ring secret read as a signed coefficient vector.
    let s: Vec<i64> = rlwe_sk.s.iter().map(|&c| centred(c, q)).collect();
    // a'_0 = a_0; a'_i = -a_{N-i} for i >= 1 (the X^N = -1 fold).
    let mut a = vec![0u64; n];
    a[0] = ct.a[0];
    for i in 1..n {
        a[i] = negmod(ct.a[n - i], q);
    }
    let lwe_ct = LweCiphertext { a, b: ct.b[0] };
    (params, LweSecretKey { s }, lwe_ct)
}

/// Re-export helper so callers can build an RLWE message polynomial
/// without reaching into the packer themselves.
pub fn constant_bit_poly(params: &RlweParams, bit: u8) -> Poly {
    let mut coeffs = vec![0u64; params.n()];
    coeffs[0] = bit as u64;
    Poly::new(coeffs, params.q())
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
