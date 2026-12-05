//! RGSW ciphertexts and the external product (U4 step 2).
//!
//! An RGSW ciphertext encrypts a polynomial mu under the RLWE secret s
//! in gadget form: for each level j of the gadget (B, l) — the same
//! gadget as LWE key switching (B = 2^10, l = 3) — it carries two RLWE
//! encryptions of *raw* values (no delta scaling):
//!
//!   z_j = Enc(mu * s * B^j)      w_j = Enc(mu * B^j)
//!
//! The **external product** of an RLWE ciphertext ct = (A, B) (phase
//! B - A*s = delta*m + e) with RGSW(mu) gadget-decomposes A and B into
//! digit polynomials and recombines:
//!
//!   P = sum_j B_j (*) W_j   ->  phase(P) = mu*B + noise
//!   Q = sum_j A_j (*) Z_j   ->  phase(Q) = mu*s*A + noise
//!   ct (*) RGSW(mu) = P - Q ->  phase    = mu*(B - A*s) = mu*delta*m + noise
//!
//! where (*) is plaintext-polynomial x ciphertext multiplication.
//! CMUX falls out immediately: CMUX(RGSW(bit), ct1, ct0) =
//! ct0 + (ct1 - ct0) (*) RGSW(bit) decrypts to ct1's message when
//! bit = 1 and ct0's when bit = 0 — the gate blind rotation is built
//! from.
//!
//! Noise, stated before measurement (the U4 evidence doc reports the
//! measured values): each digit-polynomial multiplication scales a
//! fresh error (sigma = 3.2 per coefficient) by ~sqrt(N * E[d^2]) with
//! digits d < B — sqrt(1024 * 3.5e5) * 3.2 ~ 6.1e4 per term; the
//! product sums 2*l such terms across P and Q, predicting an infinity
//! norm in the low 1e5 range against the q/4 ~ 2.5e8 decoding budget.
//! Teaching parameters throughout: this is a correctness prototype of
//! the PBS machinery, not a security claim.

use crate::lwe::{gadget_decompose, GadgetParams};
use crate::params::{LatticeParams, NttBackend, RlweParams};
use crate::poly::Poly;
use crate::rlwe::{encrypt_raw_poly, params_match, RlweCiphertext, SecretKey};
use crate::rng::Rng;

/// An RGSW ciphertext: `levels` pairs (z_j, w_j) as described above.
#[derive(Clone, Debug)]
pub struct RgswCiphertext {
    pub rows: Vec<(RlweCiphertext, RlweCiphertext)>,
    pub gadget: GadgetParams,
}

/// Encrypt the polynomial `mu` in RGSW form under `sk`.
pub fn rgsw_encrypt<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &SecretKey,
    mu: &Poly,
    gadget: &GadgetParams,
    rng: &mut Rng,
) -> RgswCiphertext {
    crate::lwe::check_gadget_covers(gadget, params.q());
    let q = params.q();
    let mu_s = backend.poly_mul(params, mu, &sk.s);
    let mut power = 1u64;
    let mut rows = Vec::with_capacity(gadget.levels);
    for _ in 0..gadget.levels {
        let z_plain = mu_s.scalar_mul(power as i64);
        let w_plain = mu.scalar_mul(power as i64);
        let z = encrypt_raw_poly(params, backend, sk, &z_plain, rng);
        let w = encrypt_raw_poly(params, backend, sk, &w_plain, rng);
        rows.push((z, w));
        power = crate::modarith::mulmod(power, gadget.base, q);
    }
    RgswCiphertext {
        rows,
        gadget: *gadget,
    }
}

/// Coefficient-wise gadget decomposition of a polynomial: returns
/// `levels` digit polynomials with coefficients < B that recombine to
/// the input exactly. Public for accelerator backends (umbra-cuda's
/// GPU external product decomposes host-side, exactly as here).
pub fn decompose_poly(x: &Poly, gadget: &GadgetParams) -> Vec<Poly> {
    let q = x.q();
    let mut levels: Vec<Vec<u64>> = vec![Vec::with_capacity(x.len()); gadget.levels];
    for &c in x.iter() {
        for (j, d) in gadget_decompose(c, gadget).into_iter().enumerate() {
            levels[j].push(d);
        }
    }
    levels.into_iter().map(|coeffs| Poly::new(coeffs, q)).collect()
}

/// Plaintext-polynomial x RLWE-ciphertext multiplication: scales the
/// phase (message and noise alike) by the polynomial.
fn ct_plain_mul<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    ct: &RlweCiphertext,
    p: &Poly,
) -> RlweCiphertext {
    RlweCiphertext {
        a: backend.poly_mul(params, &ct.a, p),
        b: backend.poly_mul(params, &ct.b, p),
        params_id: ct.params_id,
    }
}

fn ct_sub(x: &RlweCiphertext, y: &RlweCiphertext) -> RlweCiphertext {
    assert_eq!(x.params_id, y.params_id, "ct_sub across parameter sets");
    RlweCiphertext {
        a: x.a.sub(&y.a),
        b: x.b.sub(&y.b),
        params_id: x.params_id,
    }
}

fn ct_add(x: &RlweCiphertext, y: &RlweCiphertext) -> RlweCiphertext {
    assert_eq!(x.params_id, y.params_id, "ct_add across parameter sets");
    RlweCiphertext {
        a: x.a.add(&y.a),
        b: x.b.add(&y.b),
        params_id: x.params_id,
    }
}

fn zero_ct(params: &RlweParams) -> RlweCiphertext {
    let z = Poly::new(vec![0u64; params.n()], params.q());
    RlweCiphertext {
        a: z.clone(),
        b: z,
        params_id: params.set_id(),
    }
}

/// Whole-key shape gate for an RGSW ciphertext. `RgswCiphertext`'s
/// fields are public, so a literal-built or mutated key can disagree
/// with its own `gadget` header or carry row components of the wrong
/// dimension/modulus. Consumers touch rows lazily or partially — the
/// external product iterates however many rows exist (a missing row
/// is silently recombined away, an extra row is an incidental index
/// panic), and blind rotation skips a coefficient's BSK entry
/// entirely when the switched coefficient is 0 — so without this
/// up-front check a malformed entry at an untouched position is
/// silently accepted, and one at a touched position surfaces only as
/// an incidental panic deep inside polynomial multiplication. Same
/// pattern as the whole-key gate in `lwe::key_switch` and the
/// whole-BSK gate in `pbs::blind_rotate` (which calls this for every
/// entry before rotating).
pub(crate) fn check_rgsw_shape(rgsw: &RgswCiphertext, n: usize, q: u64) {
    assert_eq!(
        rgsw.rows.len(),
        rgsw.gadget.levels,
        "RGSW ciphertext: {} rows, expected gadget levels = {}",
        rgsw.rows.len(),
        rgsw.gadget.levels
    );
    for (j, (z, w)) in rgsw.rows.iter().enumerate() {
        for (which, row) in [("z", z), ("w", w)] {
            assert_eq!(
                row.a.len(),
                n,
                "RGSW ciphertext: row {j} ({which}) a dimension {} != ring degree {n}",
                row.a.len()
            );
            assert_eq!(
                row.b.len(),
                n,
                "RGSW ciphertext: row {j} ({which}) b dimension {} != ring degree {n}",
                row.b.len()
            );
            assert_eq!(
                row.a.q(),
                q,
                "RGSW ciphertext: row {j} ({which}) a modulus {} != {q}",
                row.a.q()
            );
            assert_eq!(
                row.b.q(),
                q,
                "RGSW ciphertext: row {j} ({which}) b modulus {} != {q}",
                row.b.q()
            );
        }
    }
}

/// The external product ct (*) RGSW(mu): an RLWE ciphertext whose
/// message is mu * m (polynomial product, negacyclic), where m is
/// ct's message. See the module docs for the phase derivation.
pub fn external_product<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    ct: &RlweCiphertext,
    rgsw: &RgswCiphertext,
) -> RlweCiphertext {
    // Cross-set gate: every ciphertext input must belong to params'
    // set. The input ct's binding was the one silently dropped here
    // — ct_plain_mul stamps the ROW's id onto the intermediates, so
    // a foreign ct was decomposed and recombined under the wrong
    // set and the result stamped as if it belonged (no panic, wrong
    // ciphertext). The rows were caught only incidentally by
    // ct_add's assert on an intermediate.
    assert!(
        params_match(ct, params),
        "external_product: ciphertext belongs to parameter set {:#x}, not the set {:#x} of the supplied params",
        ct.params_id,
        params.set_id()
    );
    for (j, (z, w)) in rgsw.rows.iter().enumerate() {
        for (which, row) in [("z", z), ("w", w)] {
            assert!(
                params_match(row, params),
                "external_product: RGSW row {j} ({which}) belongs to parameter set {:#x}, not the set {:#x} of the supplied params",
                row.params_id,
                params.set_id()
            );
        }
    }
    check_rgsw_shape(rgsw, params.n(), params.q());
    let a_digits = decompose_poly(&ct.a, &rgsw.gadget);
    let b_digits = decompose_poly(&ct.b, &rgsw.gadget);
    let mut p = zero_ct(params);
    let mut q_ct = zero_ct(params);
    for (j, (z, w)) in rgsw.rows.iter().enumerate() {
        p = ct_add(&p, &ct_plain_mul(params, backend, w, &b_digits[j]));
        q_ct = ct_add(&q_ct, &ct_plain_mul(params, backend, z, &a_digits[j]));
    }
    ct_sub(&p, &q_ct)
}

/// CMUX gate: decrypts to ct1's message if the RGSW-encrypted bit is
/// 1, ct0's if it is 0. The blind-rotation primitive.
pub fn cmux<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    rgsw_bit: &RgswCiphertext,
    ct1: &RlweCiphertext,
    ct0: &RlweCiphertext,
) -> RlweCiphertext {
    let diff = ct_sub(ct1, ct0);
    let selected = external_product(params, backend, &diff, rgsw_bit);
    ct_add(ct0, &selected)
}

/// The monomial X^k as a polynomial (0 <= k < N). Negative exponents
/// (rotations the other way) are -X^(N-k) under the negacyclic ring;
/// blind rotation constructs those where it needs them.
pub fn monomial(params: &RlweParams, k: usize) -> Poly {
    let mut coeffs = vec![0u64; params.n()];
    coeffs[k % params.n()] = 1;
    Poly::new(coeffs, params.q())
}

/// The constant polynomial c (coefficient 0 = c, rest 0).
pub fn constant_poly(params: &RlweParams, c: u64) -> Poly {
    let mut coeffs = vec![0u64; params.n()];
    coeffs[0] = c % params.q();
    Poly::new(coeffs, params.q())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ntt::CpuNtt;
    use crate::rlwe::{decrypt, encrypt, keygen, noise_estimate};

    const SEED: u64 = 0x00DB_1ADE_0000_0002;

    fn setup() -> (RlweParams, CpuNtt, SecretKey, Rng) {
        let params = RlweParams::new(1024);
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xE57E);
        let sk = keygen(&params, &mut rng);
        (params, backend, sk, rng)
    }

    #[test]
    #[should_panic(expected = "belongs to parameter set")]
    fn external_product_rejects_ciphertext_from_another_set() {
        // Before the gate: NO panic at all — the v1 ciphertext's
        // coefficients were gadget-decomposed and recombined under
        // v2, and the garbage result was stamped with v2's set id.
        // The input ciphertext's params_id was never consulted: the
        // row ciphertexts stamp the intermediates via ct_plain_mul,
        // so the one input whose binding was dropped was ct itself.
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, crate::ParamSet::v2());
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xC2055);
        let gadget = GadgetParams::default();
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct1 = encrypt(&p1, &backend, &sk1, &msg, &mut rng);
        let rgsw2 = rgsw_encrypt(
            &p2,
            &backend,
            &sk2,
            &constant_poly(&p2, 1),
            &gadget,
            &mut rng,
        );
        let _ = external_product(&p2, &backend, &ct1, &rgsw2);
    }

    #[test]
    #[should_panic(expected = "belongs to parameter set")]
    fn external_product_rejects_rgsw_from_another_set() {
        // Before the gate this was caught only incidentally, two
        // layers down, by ct_add's id assert on an intermediate —
        // with a message naming neither the entry point nor the
        // offending input.
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, crate::ParamSet::v2());
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xC2056);
        let gadget = GadgetParams::default();
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct2 = encrypt(&p2, &backend, &sk2, &msg, &mut rng);
        let rgsw1 = rgsw_encrypt(
            &p1,
            &backend,
            &sk1,
            &constant_poly(&p1, 1),
            &gadget,
            &mut rng,
        );
        let _ = external_product(&p2, &backend, &ct2, &rgsw1);
    }
    #[test]

    #[should_panic(expected = "gadget base must be at least 2")]
    fn rgsw_encrypt_rejects_zero_base() {
        // Previously silent: the power loop built [1, 0, 0, ...], so
        // every row past the first encrypted a zero multiple of the
        // message — a well-formed-looking RGSW key that was wrong.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams { base: 0, levels: 3 };
        let _ = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
    }

    #[test]
    #[should_panic(expected = "gadget B^levels must cover q")]
    fn rgsw_encrypt_rejects_non_covering_gadget() {
        // Struct-literal gadget bypassing GadgetParams::new: 2^4 = 16
        // cannot cover the ring modulus, so the external product's
        // decomposition of the ciphertext side dropped high digits.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams { base: 2, levels: 4 };
        let _ = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
    }

    #[test]
    #[should_panic(expected = "RGSW ciphertext")]
    fn external_product_rejects_rgsw_with_missing_row() {
        // Drop one gadget row: the product loop iterates rows, so a
        // truncated key is silently recombined from fewer levels and
        // returns a wrong ciphertext with no error at all.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let mut rgsw = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        rgsw.rows.pop();
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let _ = external_product(&params, &backend, &ct, &rgsw);
    }

    #[test]
    #[should_panic(expected = "RGSW ciphertext")]
    fn external_product_rejects_rgsw_with_extra_row() {
        // Push a duplicate row: levels + 1 rows indexes one past the
        // gadget decomposition — an incidental index panic, not a
        // shape rejection naming the key.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let mut rgsw = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        let extra = rgsw.rows[0].clone();
        rgsw.rows.push(extra);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let _ = external_product(&params, &backend, &ct, &rgsw);
    }

    #[test]
    #[should_panic(expected = "RGSW ciphertext")]
    fn external_product_rejects_rgsw_row_with_truncated_component() {
        // Replace one row component with a half-length polynomial
        // (same modulus, correct set id): without an up-front shape
        // gate this surfaces only as an incidental degree-mismatch
        // panic inside polynomial multiplication.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let mut rgsw = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        rgsw.rows[0].0.b = Poly::new(vec![0u64; params.n() / 2], params.q());
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let _ = external_product(&params, &backend, &ct, &rgsw);
    }

    #[test]
    fn external_product_with_one_and_zero() {
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let rgsw_one = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        let rgsw_zero = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 0), &gadget, &mut rng);
        for trial in 0..10 {
            let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
            let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
            let id = external_product(&params, &backend, &ct, &rgsw_one);
            let out = decrypt(&params, &backend, &sk, &id);
            assert_eq!(&out[..128], &msg[..], "trial {trial}: mu=1 must preserve");
            let zero = external_product(&params, &backend, &ct, &rgsw_zero);
            let out0 = decrypt(&params, &backend, &sk, &zero);
            assert!(out0[..128].iter().all(|&b| b == 0), "trial {trial}: mu=0 must erase");
        }
    }

    #[test]
    fn external_product_rotates_by_monomial() {
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let k = 7usize;
        let rgsw_rot = rgsw_encrypt(&params, &backend, &sk, &monomial(&params, k), &gadget, &mut rng);
        // A single 1 at position 3 must land at position 3 + k.
        let mut msg = vec![0u8; 64];
        msg[3] = 1;
        let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
        let rotated = external_product(&params, &backend, &ct, &rgsw_rot);
        let out = decrypt(&params, &backend, &sk, &rotated);
        assert_eq!(out[3 + k], 1, "rotated bit must land at 3+k");
        assert_eq!(out[..64].iter().sum::<u8>(), 1, "exactly one bit set in the window");
    }

    #[test]
    fn cmux_selects_both_ways() {
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let rgsw_one = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        let rgsw_zero = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 0), &gadget, &mut rng);
        for trial in 0..10 {
            let m1: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
            let m0: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
            let c1 = encrypt(&params, &backend, &sk, &m1, &mut rng);
            let c0 = encrypt(&params, &backend, &sk, &m0, &mut rng);
            let sel1 = cmux(&params, &backend, &rgsw_one, &c1, &c0);
            assert_eq!(&decrypt(&params, &backend, &sk, &sel1)[..128], &m1[..], "trial {trial}: bit 1");
            let sel0 = cmux(&params, &backend, &rgsw_zero, &c1, &c0);
            assert_eq!(&decrypt(&params, &backend, &sk, &sel0)[..128], &m0[..], "trial {trial}: bit 0");
        }
    }

    #[test]
    fn external_product_noise_in_predicted_band() {
        // Prediction (module docs): infinity norm in the low 1e5 range,
        // far under the q/4 budget. Seeded and deterministic.
        let (params, backend, sk, mut rng) = setup();
        let gadget = GadgetParams::default();
        let rgsw_one = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
        let budget = params.q / 4;
        let mut worst = 0u64;
        for _ in 0..10 {
            let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
            let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
            let prod = external_product(&params, &backend, &ct, &rgsw_one);
            let n = noise_estimate(&params, &backend, &sk, &prod, &msg);
            assert!(n < budget, "product noise {n} vs budget {budget}");
            worst = worst.max(n);
        }
        assert!(worst > 1_000, "product noise {worst} implausibly small — the product is not happening");
        assert!(worst < 10_000_000, "product noise {worst} far above the predicted band");
    }
}
