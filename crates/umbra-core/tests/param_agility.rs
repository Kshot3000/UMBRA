//! SOL-UMBRA-01 remediation tests — parameter agility, written from
//! OUTSIDE the crate on purpose: these tests exercise only the public
//! API, which is exactly the surface the audit found wanting.
//!
//! Covered:
//! * parameter identity includes the ring degree and every
//!   cryptographic parameter (a modified parameter version is a
//!   different identity, and ciphertexts made under it are rejected
//!   under the registered set);
//! * parameter objects reject invalid construction;
//! * compatibility is enforced across RLWE, LWE, RGSW and PBS paths;
//! * parameter swapping works across the supported execution paths
//!   (RLWE roundtrip + addition and the RGSW external product run
//!   under both registered sets; the RNS configuration identity
//!   covers its limbs and degree);
//! * the backend seam no longer hard-panics on an unregistered
//!   modulus — a foreign `LatticeParams` over q = 12289 multiplies
//!   correctly through `CpuNtt`.
//!
//! Scope limit, stated plainly (also in `docs/evidence/u5.md`): the
//! LWE/PBS layer is bound to the v1 modulus by construction (sample
//! extraction requires the shared field), so the swap demonstration
//! covers RLWE, RGSW, RNS and — in `umbra-midnight`'s tests — the
//! bridge tally. The LWE layer carries and enforces its own identity
//! (tested below via extraction from a v2 ring ciphertext).

use umbra_core::lwe::{
    extract_lwe_ciphertext, key_switch, key_switch_keygen, lwe_decrypt, lwe_encrypt,
    lwe_keygen, LweParams,
};
use umbra_core::pbs::pbs_keygen;
use umbra_core::params::LatticeParams;
use umbra_core::poly::mul_naive_negacyclic;
use umbra_core::rgsw::{constant_poly, external_product, rgsw_encrypt};
use umbra_core::{
    ct_add, decrypt, encrypt, keygen, params_match, CpuNtt, GadgetParams, NttBackend, ParamSet,
    Poly, RlweParams, Rng, RnsParams,
};

const SEED: u64 = 0x5010_0117;

#[test]
fn identity_includes_ring_degree() {
    let p1024 = RlweParams::new(1024);
    let p2048 = RlweParams::new(2048);
    let p4096 = RlweParams::new(4096);
    // Same set...
    assert_eq!(p1024.set_id(), p2048.set_id());
    assert_eq!(p2048.set_id(), p4096.set_id());
    // ...but three different identities. Before the remediation all
    // three shared one stamp, which is how mixed-degree ciphertexts
    // passed compatibility checks.
    assert_ne!(p1024.identity(), p2048.identity());
    assert_ne!(p2048.identity(), p4096.identity());
    assert_ne!(p1024.identity(), p4096.identity());
}

#[test]
fn identity_includes_every_set_field() {
    let v1 = ParamSet::v1();
    // Version alone.
    assert_ne!(ParamSet::new(99, vec![RlweParams::Q], 3, 3.2).id(), v1.id());
    // Sigma alone.
    assert_ne!(ParamSet::new(1, vec![RlweParams::Q], 3, 3.3).id(), v1.id());
    // Primitive root alone (243 = 3^5 is a primitive root of Q:
    // gcd(5, Q-1) = 1).
    assert_ne!(ParamSet::new(1, vec![RlweParams::Q], 243, 3.2).id(), v1.id());
    // Limb list alone.
    assert_ne!(
        ParamSet::new(1, vec![RlweParams::Q, RlweParams::Q2], 3, 3.2).id(),
        v1.id()
    );
    // And the identity of a concrete instance follows its set.
    let modified = RlweParams::with_set(1024, ParamSet::new(99, vec![RlweParams::Q], 3, 3.2));
    assert_ne!(modified.identity(), RlweParams::new(1024).identity());
}

#[test]
fn modified_parameter_version_ciphertexts_are_rejected() {
    // Same modulus, root and sigma as v1 — only the version differs.
    // A ciphertext made under the modified set must not be readable
    // as a v1 ciphertext.
    let modified = RlweParams::with_set(1024, ParamSet::new(99, vec![RlweParams::Q], 3, 3.2));
    let v1 = RlweParams::new(1024);
    let mut rng = Rng::from_seed(SEED);
    let sk = keygen(&modified, &mut rng);
    let ct = encrypt(&modified, &CpuNtt, &sk, &[1, 0, 1, 1], &mut rng);
    assert!(params_match(&ct, &modified));
    assert!(!params_match(&ct, &v1), "modified-version ct must not match v1");
}

#[test]
#[should_panic(expected = "was not made under these parameters")]
fn decrypt_under_the_wrong_set_panics() {
    let modified = RlweParams::with_set(1024, ParamSet::new(99, vec![RlweParams::Q], 3, 3.2));
    let v1 = RlweParams::new(1024);
    let mut rng = Rng::from_seed(SEED ^ 0xD3C);
    let sk = keygen(&modified, &mut rng);
    let ct = encrypt(&modified, &CpuNtt, &sk, &[1, 0, 1, 1], &mut rng);
    // The key is the same shape; the parameters are not. Decryption
    // must refuse, not mis-decode.
    let _ = decrypt(&v1, &CpuNtt, &sk, &ct);
}

#[test]
#[should_panic(expected = "at least one limb")]
fn paramset_rejects_empty_limbs() {
    let _ = ParamSet::new(7, vec![], 3, 3.2);
}

#[test]
#[should_panic(expected = "sigma must be finite and positive")]
fn paramset_rejects_zero_sigma() {
    let _ = ParamSet::new(7, vec![RlweParams::Q], 3, 0.0);
}

#[test]
#[should_panic(expected = "sigma must be finite and positive")]
fn paramset_rejects_nan_sigma() {
    let _ = ParamSet::new(7, vec![RlweParams::Q], 3, f64::NAN);
}

#[test]
#[should_panic(expected = "across parameter sets")]
fn cross_ring_degree_add_panics() {
    // Same set, different degrees: identities differ, so the core
    // layer refuses the addition (the bridge refuses it earlier, as
    // an error — see umbra-midnight's tests).
    let p1024 = RlweParams::new(1024);
    let p2048 = RlweParams::new(2048);
    let mut rng = Rng::from_seed(SEED ^ 0xADD);
    let sk1 = keygen(&p1024, &mut rng);
    let sk2 = keygen(&p2048, &mut rng);
    let c1 = encrypt(&p1024, &CpuNtt, &sk1, &[1], &mut rng);
    let c2 = encrypt(&p2048, &CpuNtt, &sk2, &[1], &mut rng);
    let _ = ct_add(&c1, &c2);
}

#[test]
fn swap_rlwe_and_rgsw_across_both_registered_sets() {
    // The threat model's commitment-1 acceptance shape: the same
    // operations run under v1 and under v2 with no code change —
    // only the parameter object differs.
    for set in [ParamSet::v1(), ParamSet::v2()] {
        let version = set.version();
        let params = RlweParams::with_set(1024, set);
        let mut rng = Rng::from_seed(SEED ^ 0x5AA9);
        let sk = keygen(&params, &mut rng);
        let m1: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let m2: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let c1 = encrypt(&params, &CpuNtt, &sk, &m1, &mut rng);
        let c2 = encrypt(&params, &CpuNtt, &sk, &m2, &mut rng);
        let sum = ct_add(&c1, &c2);
        let out = decrypt(&params, &CpuNtt, &sk, &sum);
        let expected: Vec<u8> = m1.iter().zip(&m2).map(|(a, b)| a ^ b).collect();
        assert_eq!(&out[..64], &expected[..], "RLWE add under set {version}");
        // RGSW external product with mu = 1 preserves the message.
        let gadget = GadgetParams::default();
        let rgsw_one = rgsw_encrypt(
            &params,
            &CpuNtt,
            &sk,
            &constant_poly(&params, 1),
            &gadget,
            &mut rng,
        );
        let prod = external_product(&params, &CpuNtt, &c1, &rgsw_one);
        let out = decrypt(&params, &CpuNtt, &sk, &prod);
        assert_eq!(&out[..64], &m1[..], "RGSW EP mu=1 under set {version}");
    }
}

#[test]
#[should_panic(expected = "was not made under these parameters")]
fn external_product_rejects_cross_set_rgsw() {
    let p1 = RlweParams::new(1024);
    let p2 = RlweParams::with_set(1024, ParamSet::v2());
    let mut rng = Rng::from_seed(SEED ^ 0xEE);
    let sk1 = keygen(&p1, &mut rng);
    let sk2 = keygen(&p2, &mut rng);
    let ct = encrypt(&p1, &CpuNtt, &sk1, &[1, 0, 1], &mut rng);
    let gadget = GadgetParams::default();
    let rgsw_v2 = rgsw_encrypt(&p2, &CpuNtt, &sk2, &constant_poly(&p2, 1), &gadget, &mut rng);
    // v1 ciphertext, v2 key, v1 params: refused.
    let _ = external_product(&p1, &CpuNtt, &ct, &rgsw_v2);
}

#[test]
fn rns_identity_includes_degree_and_limbs() {
    let pair_1024 = RnsParams::pair(1024);
    let pair_2048 = RnsParams::pair(2048);
    assert_ne!(pair_1024.id(), pair_2048.id(), "degree must enter the RNS id");
    let single = RnsParams::new(vec![RlweParams::new(1024)]);
    assert_ne!(single.id(), pair_1024.id(), "limb list must enter the RNS id");
}

#[test]
#[should_panic(expected = "was not made under these parameters")]
fn lwe_layer_rejects_a_sample_extracted_from_another_field() {
    // Extraction from a v2 ring ciphertext produces a sample over
    // q2; the LWE layer's parameters are over the v1 field. Reading
    // the sample under them must be refused, not decoded across
    // fields. (Extraction itself remains a v1-field operation — see
    // the scope note at the top of this file.)
    let p2 = RlweParams::with_set(1024, ParamSet::v2());
    let mut rng = Rng::from_seed(SEED ^ 0xE77);
    let sk = keygen(&p2, &mut rng);
    let ct = encrypt(&p2, &CpuNtt, &sk, &[1, 0, 1], &mut rng);
    let extracted = extract_lwe_ciphertext(&ct);
    let lwe_params = LweParams::new(1024);
    // The extracted secret would be the ring secret's coefficients;
    // the refusal must happen before any decoding, so any key of the
    // right length demonstrates it.
    let fake_sk = umbra_core::LweSecretKey {
        s: vec![0i64; 1024],
    };
    let _ = lwe_decrypt(&lwe_params, &fake_sk, &extracted);
}

/// A foreign `LatticeParams` implementation over the classic
/// teaching prime 12289 (primitive root 11) — never registered as a
/// parameter set anywhere in the crate.
#[derive(Debug)]
struct ForeignParams;

impl LatticeParams for ForeignParams {
    fn n(&self) -> usize {
        1024
    }
    fn q(&self) -> u64 {
        12289
    }
    fn primitive_root(&self) -> u64 {
        11
    }
    fn sigma(&self) -> f64 {
        3.2
    }
}

#[test]
fn backend_seam_handles_an_unregistered_modulus() {
    // Before the remediation, CpuNtt rebuilt its concrete params via
    // a fixed registry that panicked on any modulus but the two
    // registered primes. A foreign parameter implementation must now
    // multiply correctly instead.
    let params = ForeignParams;
    let mut rng = Rng::from_seed(SEED ^ 0xF0E1);
    let a = Poly::new(
        (0..1024).map(|_| rng.uniform_mod(12289)).collect(),
        12289,
    );
    let b = Poly::new(
        (0..1024).map(|_| rng.uniform_mod(12289)).collect(),
        12289,
    );
    let got = CpuNtt.poly_mul(&params, &a, &b);
    let want = mul_naive_negacyclic(&a, &b);
    assert_eq!(got, want, "foreign-modulus product must match the naive oracle");
    // The reconstruction is honest about what it built: an ad-hoc
    // version-0 set, not an alias of a registered one.
    let concrete = RlweParams::reconstruct(1024, 12289, 11, 3.2);
    assert_eq!(concrete.set().version(), 0);
    assert_ne!(concrete.set_id(), ParamSet::v1().id());
    assert_ne!(concrete.set_id(), ParamSet::v2().id());
}

// ---------------------------------------------------------------------------
// REVERIFY-2 (SOL-UMBRA-01): source-identity enforcement at the
// key-switch and PBS boundaries. The failed head checked only the
// target identity at the switch, and neither the input identity nor
// the v1 ring boundary at PBS construction / blind rotation.
// ---------------------------------------------------------------------------

use umbra_core::lwe::KeySwitchKey;

fn switch_pair() -> (LweParams, KeySwitchKey, LweParams, Rng) {
    let mut rng = Rng::from_seed(SEED ^ 0x5717_2);
    let src_params = LweParams::new(1024);
    let src_sk = lwe_keygen(&src_params, &mut rng);
    let tgt_params = LweParams::new(512);
    let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
    let ksk = key_switch_keygen(
        &src_params,
        &src_sk,
        &tgt_params,
        &tgt_sk,
        &GadgetParams::default(),
        &mut rng,
    );
    (src_params, ksk, tgt_params, rng)
}

#[test]
#[should_panic(expected = "source parameters")]
fn key_switch_rejects_v2_extracted_input() {
    // A sample extracted from a v2 ring ciphertext has the v1
    // switch's input dimension (1024) but carries the q2 identity;
    // the switch must refuse it before reading coefficients under
    // the wrong modulus.
    let (_src_params, ksk, tgt_params, mut rng) = switch_pair();
    let p2 = RlweParams::with_set(1024, ParamSet::v2());
    let sk2 = keygen(&p2, &mut rng);
    let ct2 = encrypt(&p2, &CpuNtt, &sk2, &[1u8; 8], &mut rng);
    let extracted = extract_lwe_ciphertext(&ct2);
    assert_eq!(extracted.a.len(), 1024);
    let _ = key_switch(&tgt_params, &ksk, &extracted);
}

#[test]
#[should_panic(expected = "source parameters")]
fn key_switch_rejects_restamped_same_shape_input() {
    // Same dimension, validly encrypted — but the stamp does not
    // match the key's recorded source identity, so the input is
    // refused rather than processed. (The stamp is a compatibility
    // content address, not authentication: this check exists to
    // catch cross-set misuse, and a mismatched stamp is exactly
    // what cross-set misuse looks like at this seam.)
    let (src_params, ksk, tgt_params, mut rng) = switch_pair();
    let src_sk = lwe_keygen(&src_params, &mut rng);
    let mut ct = lwe_encrypt(&src_params, &src_sk, 1, &mut rng);
    ct.params_id ^= 0x5A5A;
    let _ = key_switch(&tgt_params, &ksk, &ct);
}

#[test]
#[should_panic(expected = "v1 parameter set")]
fn pbs_keygen_rejects_v2_ring_params() {
    // PBS construction under a v2 ring must be refused outright:
    // the failed head happily built a v1 target KSK for it.
    let mut rng = Rng::from_seed(SEED ^ 0x9B5);
    let p2 = RlweParams::with_set(1024, ParamSet::v2());
    let ring_sk = keygen(&p2, &mut rng);
    let in_params = LweParams::new(1024);
    let in_sk = lwe_keygen(&in_params, &mut rng);
    let tgt_params = LweParams::new(512);
    let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
    let _ = pbs_keygen(
        &p2,
        &CpuNtt,
        &ring_sk,
        &in_sk,
        &tgt_params,
        &tgt_sk,
        &GadgetParams::default(),
        &mut rng,
    );
}
