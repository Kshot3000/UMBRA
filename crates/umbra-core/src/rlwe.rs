//! RLWE encryption over R_q = Z_q[X]/(X^N + 1).
//!
//! # Scheme (secret-key, TFHE/LWE-style shape)
//!
//! * Secret: `s`, a ternary polynomial (coefficients in {-1, 0, 1}).
//! * Encrypt a binary message polynomial `m` (coefficients in {0, 1}):
//!   pick a uniform random `a`, a Gaussian error `e` (sigma = 3.2), and set
//!       b = a*s + e + delta*m,   delta = q/2
//!   The ciphertext is the pair (a, b).
//! * Decrypt: compute v = b - a*s = e + delta*m. Each coefficient of v is
//!   therefore either "near 0" (message bit 0) or "near delta" (bit 1),
//!   where "near" means within the accumulated noise. Decode by whichever
//!   of {0, delta} is closer on the circle mod q.
//!
//! # Noise, honestly
//!
//! Decryption of a *fresh* ciphertext only ever sees `e`: the `a*s` term
//! cancels exactly because decryption recomputes the same product. The
//! noise budget is spent by *homomorphic operations*:
//! * Addition: noises add. |e1 + e2| <= |e1| + |e2| — linear growth.
//! * Scalar multiplication by k: noise scales by |k|.
//! * (Ciphertext x ciphertext multiplication is where noise explodes and
//!   relinearisation / bootstrapping become necessary. Phase 1 does not
//!   implement it, and says so — that operation is exactly what Phase 2's
//!   programmable bootstrapping exists to rescue.)
//!
//! Decoding fails only when a noise coefficient reaches delta/2 = q/4 in
//! magnitude. `noise_estimate` measures the real centred error so callers
//! (and tests) can watch the budget being spent instead of guessing.
//!
//! Plaintext space is (Z/2)^N: adding two ciphertexts whose bits are both
//! 1 in a coefficient gives 2*delta = q - 1 ≡ -1 (mod q), which is within
//! 1 of 0 and decodes to 0 = 1 + 1 (mod 2). The off-by-one is the price of
//! an odd q with delta = floor(q/2); it is three orders of magnitude below
//! the decoding radius and is covered by the noise estimate.

use crate::modarith::centred;
use crate::params::{BinaryPacker, CiphertextPacker, LatticeParams, NttBackend, RlweParams};
use crate::poly::Poly;
use crate::rng::Rng;

#[derive(Clone, Debug)]
pub struct SecretKey {
    pub s: Poly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RlweCiphertext {
    pub(crate) a: Poly,
    pub(crate) b: Poly,
    /// Full parameter identity this ciphertext was made under
    /// (`RlweParams::identity`: parameter set + ring degree + every
    /// cryptographic parameter; U5 step 1 stamped the set id alone,
    /// the SOL-UMBRA-01 remediation widened it). Homomorphic
    /// operations assert matching ids; a ciphertext read under the
    /// wrong parameters is rejected by `params_match`, never silently
    /// mis-decoded.
    pub(crate) params_id: u64,
}

impl RlweCiphertext {
    /// Build a ciphertext from its parts. The two polynomials must
    /// live in the same ring (same degree, same modulus) — a
    /// mismatched pair is rejected here instead of panicking later
    /// inside an operation.
    pub fn new(a: Poly, b: Poly, params_id: u64) -> Self {
        assert_eq!(a.len(), b.len(), "ciphertext halves differ in ring degree");
        assert_eq!(a.q(), b.q(), "ciphertext halves differ in modulus");
        Self { a, b, params_id }
    }

    pub fn a(&self) -> &Poly {
        &self.a
    }

    pub fn b(&self) -> &Poly {
        &self.b
    }

    /// The parameter identity this ciphertext was made under.
    pub fn params_id(&self) -> u64 {
        self.params_id
    }

    /// Ring degree of this ciphertext's polynomials.
    pub fn ring_degree(&self) -> usize {
        self.a.len()
    }
}

/// True when this ciphertext was made under exactly `params`
/// (same set, same ring degree, same cryptographic parameters).
/// The rejection gate for cross-parameter reads.
pub fn params_match(ct: &RlweCiphertext, params: &RlweParams) -> bool {
    ct.params_id == params.identity()
}

/// Whole-secret shape gate. `SecretKey`'s field is public, so a
/// literal-built or mutated secret can disagree with the ring it is
/// used under. The NTT product reads only the first N coefficients
/// of each operand, so an over-long secret was *silently truncated*
/// to a different secret, and a secret built over another modulus
/// was silently reinterpreted mod q (the NTT path never compares
/// operand moduli) — decryption then returned garbage bits with no
/// error anywhere. A short secret surfaced only as an incidental
/// index / degree panic inside the backend. Same pattern as the
/// whole-key gates in `lwe::key_switch` and `rgsw::external_product`.
fn check_secret_key_shape(params: &RlweParams, sk: &SecretKey) {
    assert_eq!(
        sk.s.len(),
        params.n,
        "RLWE secret key: dimension {} != ring degree {}",
        sk.s.len(),
        params.n
    );
    assert_eq!(
        sk.s.q(),
        params.q,
        "RLWE secret key: modulus {} != ring modulus {}",
        sk.s.q(),
        params.q
    );
}

/// Whole-ciphertext shape gate against the ring, for the entry
/// points that take params. An over-long `a` was silently truncated
/// by the NTT product in `phase` (only the first N coefficients are
/// read) while `b` decoded as if nothing were wrong — a malformed
/// ciphertext silently mis-decoded, exactly what this module's
/// `params_id` documentation promises never happens. The other
/// shape mismatches surfaced only as incidental Poly panics whose
/// existence depended on which component was wrong.
fn check_ciphertext_shape(params: &RlweParams, ct: &RlweCiphertext) {
    assert_eq!(
        ct.a.len(),
        params.n,
        "RLWE ciphertext: a dimension {} != ring degree {}",
        ct.a.len(),
        params.n
    );
    assert_eq!(
        ct.b.len(),
        params.n,
        "RLWE ciphertext: b dimension {} != ring degree {}",
        ct.b.len(),
        params.n
    );
    assert_eq!(
        ct.a.q(),
        params.q,
        "RLWE ciphertext: a modulus {} != ring modulus {}",
        ct.a.q(),
        params.q
    );
    assert_eq!(
        ct.b.q(),
        params.q,
        "RLWE ciphertext: b modulus {} != ring modulus {}",
        ct.b.q(),
        params.q
    );
}

/// Internal-consistency gate for the params-free homomorphic ops
/// (`ct_add`, `ct_scalar_mul`). Those ops add / scale `a` and `b`
/// separately and never compare the two components of one
/// ciphertext, so a ciphertext whose `a` and `b` disagree in length
/// or modulus propagated its malformed shape under a valid
/// `params_id` indefinitely. There is no ring to check against
/// here — the pair can at least be checked against itself.
fn check_ciphertext_pair_shape(ct: &RlweCiphertext) {
    assert_eq!(
        ct.a.len(),
        ct.b.len(),
        "RLWE ciphertext: a dimension {} != b dimension {}",
        ct.a.len(),
        ct.b.len()
    );
    assert_eq!(
        ct.a.q(),
        ct.b.q(),
        "RLWE ciphertext: a modulus {} != b modulus {}",
        ct.a.q(),
        ct.b.q()
    );
}

pub fn keygen(params: &RlweParams, rng: &mut Rng) -> SecretKey {
    let s = Poly::new(
        (0..params.n)
            .map(|_| {
                let t = rng.ternary();
                if t < 0 {
                    params.q - 1
                } else {
                    t as u64
                }
            })
            .collect(),
        params.q,
    );
    SecretKey { s }
}

fn random_uniform_poly(params: &RlweParams, rng: &mut Rng) -> Poly {
    Poly::new(
        (0..params.n).map(|_| rng.uniform_mod(params.q)).collect(),
        params.q,
    )
}

fn gaussian_poly(params: &RlweParams, rng: &mut Rng) -> Poly {
    Poly::new(
        (0..params.n)
            .map(|_| {
                let e = rng.gaussian(params.sigma);
                if e < 0 {
                    (params.q as i64 + e) as u64
                } else {
                    e as u64
                }
            })
            .collect(),
        params.q,
    )
}

/// Encrypt a raw polynomial plaintext: b = a*s + e + plain, with no
/// delta scaling. This is the primitive RGSW key material is built
/// from — a switching/bootstrapping key encrypts known *values*
/// (mu * B^j, mu * s * B^j), not delta-scaled bits. `encrypt_poly` is
/// this function at plain = delta * m.
pub fn encrypt_raw_poly<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    plain: &Poly,
    rng: &mut Rng,
) -> RlweCiphertext {
    check_secret_key_shape(params, sk);
    assert_eq!(
        plain.len(),
        params.n,
        "RLWE plaintext: dimension {} != ring degree {}",
        plain.len(),
        params.n
    );
    assert_eq!(
        plain.q(),
        params.q,
        "RLWE plaintext: modulus {} != ring modulus {}",
        plain.q(),
        params.q
    );
    let a = random_uniform_poly(params, rng);
    let e = gaussian_poly(params, rng);
    let a_s = backend.poly_mul(params, &a, &sk.s);
    let b = a_s.add(&e).add(plain);
    RlweCiphertext {
        a,
        b,
        params_id: params.identity(),
    }
}

/// Encrypt a packed message polynomial (raw 0/1 coefficients).
///
/// The 0/1 contract is enforced here, release-active: this entry point
/// bypasses `BinaryPacker` (which gates its own inputs), and an
/// unchecked coefficient is silently re-encoded by the delta scaling —
/// 2 scales to 2*delta = q-1, which decodes as bit 0, and q-1 scales
/// to delta+1, which decodes as bit 1. A caller who built the message
/// polynomial by hand got a different plaintext than they asked for,
/// with no error anywhere. Arbitrary ring elements remain available
/// through `encrypt_raw_poly`, which is the documented raw primitive.
pub fn encrypt_poly<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    msg: &Poly,
    rng: &mut Rng,
) -> RlweCiphertext {
    assert!(
        msg.iter().all(|&c| c <= 1),
        "encrypt_poly takes raw 0/1 message coefficients; \
         use encrypt_raw_poly for arbitrary ring elements"
    );
    let delta_m = msg.scalar_mul(params.delta() as i64);
    encrypt_raw_poly(params, backend, sk, &delta_m, rng)
}

/// Encrypt message bits using the binary packer.
pub fn encrypt<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    message_bits: &[u8],
    rng: &mut Rng,
) -> RlweCiphertext {
    let msg = BinaryPacker.pack(params, message_bits);
    encrypt_poly(params, backend, sk, &msg, rng)
}

/// Phase polynomial v = b - a*s = e + delta*m (still encoded).
/// Panics if the ciphertext was not made under `params` — decryption
/// and every diagnostic built on the phase go through here, so a
/// cross-parameter read fails loudly instead of mis-decoding.
pub fn phase<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    ct: &RlweCiphertext,
) -> Poly {
    assert!(
        params_match(ct, params),
        "ciphertext was not made under these parameters (identity {:#x} vs {:#x})",
        ct.params_id,
        params.identity()
    );
    check_secret_key_shape(params, sk);
    check_ciphertext_shape(params, ct);
    let a_s = backend.poly_mul(params, &ct.a, &sk.s);
    ct.b.sub(&a_s)
}

fn decode_bit(coeff: u64, q: u64, delta: u64) -> u8 {
    // Circular distance to 0 vs to delta.
    let d0 = coeff.min(q - coeff);
    let d1 = if coeff >= delta {
        coeff - delta
    } else {
        delta - coeff
    }
    .min(
        q - if coeff >= delta {
            coeff - delta
        } else {
            delta - coeff
        },
    );
    if d0 <= d1 {
        0
    } else {
        1
    }
}

/// Decrypt to message bits (length = N; callers slice to their message).
pub fn decrypt<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    ct: &RlweCiphertext,
) -> Vec<u8> {
    let v = phase(params, backend, sk, ct);
    v.iter()
        .map(|&c| decode_bit(c, params.q, params.delta()))
        .collect()
}

/// Infinity norm of the centred noise, given the *known* plaintext.
/// (A reference-build diagnostic: a real decryptor does not know the
/// plaintext, which is precisely why noise must be budgeted in advance.)
pub fn noise_estimate<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    ct: &RlweCiphertext,
    known_msg_bits: &[u8],
) -> u64 {
    let v = phase(params, backend, sk, ct);
    let msg = BinaryPacker.pack(params, known_msg_bits);
    let delta_m = msg.scalar_mul(params.delta() as i64);
    let noise = v.sub(&delta_m);
    noise
        .iter()
        .map(|&c| centred(c, params.q).unsigned_abs())
        .max()
        .unwrap_or(0)
}

/// Homomorphic addition. Plaintexts add in (Z/2)^N; noises add too.
/// Adding ciphertexts from different parameter sets is a defect and
/// panics — cross-set mixing must be caught, never computed.
pub fn ct_add(x: &RlweCiphertext, y: &RlweCiphertext) -> RlweCiphertext {
    assert_eq!(
        x.params_id, y.params_id,
        "ct_add across parameter sets: {:#x} vs {:#x}",
        x.params_id, y.params_id
    );
    check_ciphertext_pair_shape(x);
    check_ciphertext_pair_shape(y);
    RlweCiphertext {
        a: x.a.add(&y.a),
        b: x.b.add(&y.b),
        params_id: x.params_id,
    }
}

/// Homomorphic plaintext scalar multiplication. Noise scales by |k|;
/// the plaintext bit scales by k mod 2 (see module docs for the ±1 slack).
pub fn ct_scalar_mul(x: &RlweCiphertext, k: i64) -> RlweCiphertext {
    check_ciphertext_pair_shape(x);
    RlweCiphertext {
        a: x.a.scalar_mul(k),
        b: x.b.scalar_mul(k),
        params_id: x.params_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ntt::CpuNtt;

    const SEED: u64 = 0x00DB_1ADE_0000_0001;

    fn setup2() -> (RlweParams, CpuNtt, SecretKey, Rng) {
        let params = RlweParams::new(1024);
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED);
        let sk = keygen(&params, &mut rng);
        (params, backend, sk, rng)
    }

    #[test]
    #[should_panic(expected = "ciphertext was not made under these parameters")]
    fn decrypt_rejects_ciphertext_from_another_set() {
        // The ciphertext doc promises a cross-set read is rejected by
        // the params_match gate, "never silently mis-decoded". Before
        // the gate was enforced at the read entry points, this died
        // only incidentally inside Poly with a "modulus mismatch"
        // message — an accident of the coefficient representation,
        // not the documented rejection.
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, crate::ParamSet::v2());
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xC2055);
        let sk2 = keygen(&p2, &mut rng);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct2 = encrypt(&p2, &backend, &sk2, &msg, &mut rng);
        let _ = decrypt(&p1, &backend, &sk2, &ct2);
    }
    #[test]

    #[should_panic(expected = "sigma must be finite and positive")]
    fn encrypt_rejects_zero_sigma_params() {
        // End-to-end version of the silent case: RlweParams fields are
        // public, so a zero sigma can be written straight into a params
        // instance (CpuNtt rebuilds params exactly this way). Before
        // the sampler gate, this encrypted with NO error term — the
        // phase was the plaintext exactly and the secret was linearly
        // recoverable — with no error raised anywhere.
        let mut params = RlweParams::new(1024);
        params.sigma = 0.0;
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED);
        let sk = keygen(&params, &mut rng);
        let msg = vec![1u8, 0, 1, 1];
        let _ = encrypt(&params, &backend, &sk, &msg, &mut rng);
    }

    #[test]
    fn encrypt_decrypt_roundtrip_many_trials() {
        let (params, backend, sk, mut rng) = setup2();
        for trial in 0..25 {
            let msg: Vec<u8> = (0..256).map(|_| rng.next_below(2) as u8).collect();
            let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
            let out = decrypt(&params, &backend, &sk, &ct);
            assert_eq!(&out[..msg.len()], &msg[..], "trial {trial}");
        }
    }

    #[test]
    #[should_panic(expected = "encrypt_poly takes raw 0/1 message coefficients")]
    fn encrypt_poly_rejects_coefficient_two() {
        // Probe-verified silent on main: coefficient 2 scales to
        // 2*delta = q-1 and decodes as bit 0 — a different plaintext
        // than the caller asked for, with no error anywhere.
        let (params, backend, sk, mut rng) = setup2();
        let mut coeffs = vec![0u64; params.n];
        coeffs[0] = 2;
        let msg = Poly::new(coeffs, params.q);
        let _ = encrypt_poly(&params, &backend, &sk, &msg, &mut rng);
    }

    #[test]
    #[should_panic(expected = "encrypt_poly takes raw 0/1 message coefficients")]
    fn encrypt_poly_rejects_coefficient_minus_one() {
        // Probe-verified silent on main: coefficient q-1 (=-1) scales
        // to delta+1 and decodes as bit 1.
        let (params, backend, sk, mut rng) = setup2();
        let mut coeffs = vec![0u64; params.n];
        coeffs[params.n - 1] = params.q - 1;
        let msg = Poly::new(coeffs, params.q);
        let _ = encrypt_poly(&params, &backend, &sk, &msg, &mut rng);
    }

    #[test]
    fn encrypt_poly_accepts_bit_coefficients_at_every_position() {
        // Positive control: the gate must not reject legitimate bit
        // polynomials, including bits in the last coefficient (the
        // rejection tests above probe positions 0 and N-1).
        let (params, backend, sk, mut rng) = setup2();
        let msg_bits: Vec<u8> = (0..params.n).map(|i| (i % 2) as u8).collect();
        let msg = BinaryPacker.pack(&params, &msg_bits);
        let ct = encrypt_poly(&params, &backend, &sk, &msg, &mut rng);
        let out = decrypt(&params, &backend, &sk, &ct);
        assert_eq!(&out[..], &msg_bits[..]);
    }

    #[test]
    fn homomorphic_add_decrypts_to_xor_sum() {
        let (params, backend, sk, mut rng) = setup2();
        let m1: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
        let m2: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
        let c1 = encrypt(&params, &backend, &sk, &m1, &mut rng);
        let c2 = encrypt(&params, &backend, &sk, &m2, &mut rng);
        let sum = ct_add(&c1, &c2);
        let out = decrypt(&params, &backend, &sk, &sum);
        let expected: Vec<u8> = m1.iter().zip(&m2).map(|(a, b)| a ^ b).collect();
        assert_eq!(&out[..128], &expected[..]);
    }

    #[test]
    fn scalar_mul_by_odd_and_even() {
        let (params, backend, sk, mut rng) = setup2();
        let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        // x3: plaintext bit unchanged (3 mod 2 = 1), noise triples.
        let out3 = decrypt(&params, &backend, &sk, &ct_scalar_mul(&ct, 3));
        assert_eq!(&out3[..128], &msg[..]);
        // x2: plaintext bit -> 0 (2 mod 2 = 0).
        let out2 = decrypt(&params, &backend, &sk, &ct_scalar_mul(&ct, 2));
        assert!(out2[..128].iter().all(|&b| b == 0));
    }

    #[test]
    fn noise_grows_but_stays_far_under_budget() {
        let (params, backend, sk, mut rng) = setup2();
        let budget = params.q / 4; // delta/2: decoding radius
        let m1: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let m2: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let c1 = encrypt(&params, &backend, &sk, &m1, &mut rng);
        let c2 = encrypt(&params, &backend, &sk, &m2, &mut rng);
        let n_fresh = noise_estimate(&params, &backend, &sk, &c1, &m1);
        assert!(n_fresh > 0 && n_fresh < budget);
        let xor: Vec<u8> = m1.iter().zip(&m2).map(|(a, b)| a ^ b).collect();
        let sum = ct_add(&c1, &c2);
        // Noise of the sum, measured against the XOR plaintext, includes
        // the ±1 encoding slack where both bits were 1.
        let n_sum = noise_estimate(&params, &backend, &sk, &sum, &xor);
        assert!(n_sum < budget, "sum noise {n_sum} vs budget {budget}");
        assert!(
            n_sum >= n_fresh || n_fresh < 50,
            "noise should not shrink by adding"
        );
        let tripled = ct_scalar_mul(&c1, 3);
        let n_tripled = noise_estimate(&params, &backend, &sk, &tripled, &m1);
        assert!(n_tripled < budget);
        assert!(n_tripled >= n_fresh, "scalar mul must not reduce noise");
    }

    #[test]
    #[should_panic(expected = "RLWE ciphertext: a dimension")]
    fn decrypt_rejects_ciphertext_with_overlong_a() {
        // The NTT product reads only the first N coefficients of a,
        // so before the shape gate this ciphertext — a valid
        // encryption with garbage appended to a — decrypted silently
        // as if the extra coefficients did not exist.
        let (params, backend, sk, mut rng) = setup2();
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let mut a = ct.a.as_slice().to_vec();
        a.extend_from_slice(&[7u64; 16]);
        let bad = RlweCiphertext {
            a: Poly::new(a, params.q),
            ..ct
        };
        let _ = decrypt(&params, &backend, &sk, &bad);
    }

    #[test]
    #[should_panic(expected = "RLWE secret key: dimension")]
    fn decrypt_rejects_secret_with_overlong_s() {
        // Same silent truncation, on the secret: the product reads
        // only the first N coefficients of s, so an over-long secret
        // was silently a *different* secret and decryption returned
        // garbage bits with no error.
        let (params, backend, sk, mut rng) = setup2();
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let mut s = sk.s.as_slice().to_vec();
        s.extend_from_slice(&[1u64; 16]);
        let bad_sk = SecretKey {
            s: Poly::new(s, params.q),
        };
        let _ = decrypt(&params, &backend, &bad_sk, &ct);
    }

    #[test]
    #[should_panic(expected = "RLWE secret key: modulus")]
    fn encrypt_rejects_secret_from_another_modulus() {
        // The NTT path never compares operand moduli, so a secret
        // built over Q2 was silently reinterpreted mod Q. (The naive
        // path caught this only incidentally, via check_compat.)
        let (params, backend, _sk, mut rng) = setup2();
        let bad_sk = SecretKey {
            s: Poly::new(vec![0u64; params.n], crate::RlweParams::Q2),
        };
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let _ = encrypt(&params, &backend, &bad_sk, &msg, &mut rng);
    }

    #[test]
    #[should_panic(expected = "RLWE plaintext: dimension")]
    fn encrypt_raw_rejects_wrong_length_plaintext() {
        let (params, backend, sk, mut rng) = setup2();
        let plain = Poly::new(vec![0u64; 5], params.q);
        let _ = encrypt_raw_poly(&params, &backend, &sk, &plain, &mut rng);
    }

    #[test]
    #[should_panic(expected = "RLWE ciphertext: a dimension")]
    fn ct_add_rejects_internally_inconsistent_ciphertext() {
        // ct_add adds a-to-a and b-to-b and never compared the two
        // components of one ciphertext, so this malformed pair
        // (a of length 8, b of length 16, same params_id on both
        // operands) added "successfully" and propagated its shape.
        let (params, _backend, _sk, _rng) = setup2();
        let bad = RlweCiphertext {
            a: Poly::new(vec![0u64; 8], params.q),
            b: Poly::new(vec![0u64; 16], params.q),
            params_id: params.set_id(),
        };
        let _ = ct_add(&bad, &bad.clone());
    }
}
