//! Parameters and the crypto-agility traits (blueprint Phase 3, sketched
//! now so Phase 1 code is written against them from day one).
//!
//! # Modulus choice
//!
//! Phase 1 uses q = 998244353 = 119 * 2^23 + 1, primitive root 3.
//!
//! Why this prime instead of the classic RLWE teaching prime 12289?
//! * 12289 = 3 * 2^12 + 1 only supports NTT lengths up to 4096 and leaves
//!   almost no noise headroom at N = 1024 with delta = q/2 encoding once
//!   you do anything beyond a handful of additions.
//! * 998244353 supports *negacyclic* transforms for every N in
//!   {1024, 2048, 4096} (we need a primitive 2N-th root, and 2N | q-1 for
//!   N up to 2^22), is a well-known, heavily tested NTT prime, and its
//!   ~30-bit size is exactly the "one RNS limb" size discussed in
//!   docs/ARCHITECTURE_CRITIQUE.md — Phase 2/3 can treat this field as a
//!   single limb and add limbs for larger moduli without changing shape.
//!
//! Honest limits: a single ~30-bit modulus at these N is a *teaching*
//! parameter set. It is not chosen from the Lattice Estimator, carries no
//! claimed security level, and must not be used to protect real data.

use crate::poly::Poly;

/// Anything that describes a ring R_q = Z_q[X]/(X^N + 1).
pub trait LatticeParams: std::fmt::Debug {
    /// Ring degree N (a power of two).
    fn n(&self) -> usize;
    /// Prime modulus q.
    fn q(&self) -> u64;
    /// Smallest primitive root of q.
    fn primitive_root(&self) -> u64;
    /// Gaussian error standard deviation.
    fn sigma(&self) -> f64;
    /// Message encoding scale, delta = q/2 for binary messages.
    fn delta(&self) -> u64 {
        self.q() / 2
    }
}

/// A versioned, content-addressed parameter set (U5 step 1). The id
/// is FNV-1a over the canonical encoding (version, limbs, root, sigma
/// bits) — a content address, NOT a cryptographic commitment; a
/// SHA-256 address is the named production follow-up. Two sets that
/// differ in any field have different ids, and the id is what
/// ciphertexts and commitments carry so a set is never silently
/// swapped for another.
///
/// SOL-UMBRA-01 remediation: the fields are private. A `ParamSet` can
/// only be built through `new`/`v1`/`v2` (which validate their inputs
/// and compute the id from the values), so no caller can mutate a
/// field after construction and desynchronise the stored id from the
/// values it names — parameter objects are immutable through their
/// public API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSet {
    version: u32,
    /// RNS limbs (moduli), in order. One limb for the Phase 1 sets.
    limbs: Vec<u64>,
    primitive_root: u64,
    sigma_bits: u64,
    id: u64,
}

impl ParamSet {
    fn content_id(version: u32, limbs: &[u64], primitive_root: u64, sigma: f64) -> u64 {
        let mut h: u64 = 14_695_981_039_346_656_037;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(1_099_511_628_211);
            }
        };
        mix(&version.to_le_bytes());
        for &limb in limbs {
            mix(&limb.to_le_bytes());
        }
        mix(&primitive_root.to_le_bytes());
        mix(&sigma.to_bits().to_le_bytes());
        h
    }

    pub fn new(version: u32, limbs: Vec<u64>, primitive_root: u64, sigma: f64) -> Self {
        assert!(!limbs.is_empty(), "a parameter set needs at least one limb");
        assert!(
            limbs.iter().all(|&l| l > 2),
            "every limb must be a modulus > 2"
        );
        // The content id faithfully binds whatever sigma it is given —
        // including a NaN, zero, or infinite one, which would make every
        // encryption under this set noiseless or garbage-noised with no
        // error anywhere (see `Rng::gaussian`). A set that cannot
        // sample its error distribution must never be minted.
        assert!(
            sigma.is_finite() && sigma > 0.0,
            "parameter set sigma must be finite and positive, got {sigma}"
        );
        let id = Self::content_id(version, &limbs, primitive_root, sigma);
        Self {
            version,
            limbs,
            primitive_root,
            sigma_bits: sigma.to_bits(),
            id,
        }
    }

    /// The content-addressed id of this set (see the type docs).
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// RNS limbs (moduli), in order.
    pub fn limbs(&self) -> &[u64] {
        &self.limbs
    }

    pub fn primitive_root(&self) -> u64 {
        self.primitive_root
    }

    /// The id the *current fields* hash to, recomputed from scratch.
    /// `new` stores exactly this value in `id`; anything else found in
    /// the field means the set was built by struct literal (the fields
    /// are public, as with `GadgetParams` and `RlweCiphertext`) or was
    /// mutated after construction.
    pub fn computed_id(&self) -> u64 {
        Self::content_id(
            self.version,
            &self.limbs,
            self.primitive_root,
            f64::from_bits(self.sigma_bits),
        )
    }

    /// Fail loudly if the stored `id` is not the content address of
    /// the fields it travels with. A stored id is a claim, not a proof:
    /// every gate that keys on it (the cross-set read gate
    /// `params_match`, the RNS configuration id, the tally/midnight
    /// surfaces) is only as sound as this check, so it runs at the
    /// choke points — `RlweParams::set_id`, `RlweParams::with_set`,
    /// `RlweParams::validate` — in every build mode. Failing here beats
    /// a forged or stale id silently passing a ciphertext off as
    /// belonging to a set it was never made under.
    pub fn assert_id_current(&self) {
        assert_eq!(
            self.id,
            self.computed_id(),
            "parameter set id does not match its contents: a stored content \
             id is never trusted — ParamSet::new is the only construction \
             that mints one"
        );
    }

    /// Version 1: the Phase 1 values, unchanged.
    pub fn v1() -> Self {
        Self::new(1, vec![RlweParams::Q], RlweParams::PRIMITIVE_ROOT, 3.2)
    }

    /// Version 2: the same shape over the second ~30-bit NTT prime
    /// q2 = 897581057 = 107 * 2^23 + 1 (verified in the RNS tests).
    pub fn v2() -> Self {
        Self::new(2, vec![RlweParams::Q2], RlweParams::PRIMITIVE_ROOT, 3.2)
    }

    /// The registered set for a known single-limb modulus, if one
    /// exists. This is the whole registry: v1 and v2. Anything else
    /// returns `None` — an unregistered prime is never silently
    /// defaulted to a registered set.
    pub fn try_for_modulus(q: u64) -> Option<Self> {
        match q {
            RlweParams::Q => Some(Self::v1()),
            RlweParams::Q2 => Some(Self::v2()),
            _ => None,
        }
    }

    /// The set for a known single-limb modulus (used where code
    /// rebuilds concrete params from trait values, e.g. `CpuNtt`).
    /// Panics on an unknown modulus — an unregistered prime must be
    /// added as a versioned set, never silently defaulted. Callers
    /// that can handle unregistered moduli should use
    /// [`RlweParams::reconstruct`] or `try_for_modulus` instead.
    pub fn for_modulus(q: u64) -> Self {
        Self::try_for_modulus(q)
            .unwrap_or_else(|| panic!("no versioned parameter set for modulus {q}"))
    }

    pub fn sigma(&self) -> f64 {
        f64::from_bits(self.sigma_bits)
    }
}

/// The concrete Phase 1 parameter set.
///
/// SOL-UMBRA-01 remediation: the fields are crate-private. Outside
/// this crate the values are read through the accessors below (and
/// the `LatticeParams` trait), and instances are built only through
/// the validating constructors — a caller cannot mutate `n`, `q`,
/// `sigma` or the set after construction and leave a ciphertext's
/// recorded identity describing different parameters than the ones
/// in force.
#[derive(Clone, Debug, PartialEq)]
pub struct RlweParams {
    pub(crate) n: usize,
    pub(crate) q: u64,
    pub(crate) primitive_root: u64,
    pub(crate) sigma: f64,
    /// The versioned set this instance belongs to (U5 step 1).
    pub(crate) set: ParamSet,
}

impl Default for RlweParams {
    fn default() -> Self {
        Self::new(1024)
    }
}

impl RlweParams {
    pub const Q: u64 = 998_244_353;
    pub const PRIMITIVE_ROOT: u64 = 3;
    /// Second ~30-bit NTT prime (U5 step 2): 897581057 = 107 * 2^23 + 1,
    /// primitive root 3. Primality and the twist-root order are verified
    /// in `rns.rs` tests, not taken on faith.
    pub const Q2: u64 = 897_581_057;

    pub fn new(n: usize) -> Self {
        Self::with_set(n, ParamSet::v1())
    }

    /// Build from an explicit versioned set (single-limb sets only;
    /// multi-limb configurations live in `RnsParams`).
    pub fn with_set(n: usize, set: ParamSet) -> Self {
        assert!(
            matches!(n, 1024 | 2048 | 4096),
            "Phase 1 supports N in {{1024, 2048, 4096}}, got {n}"
        );
        assert_eq!(set.limbs.len(), 1, "RlweParams takes a single-limb set");
        // Reject a forged/stale id at construction, not at first use:
        // the fields below are derived from the set, so a set whose id
        // does not address them would poison every ciphertext minted
        // under the params built here.
        set.assert_id_current();
        let p = Self {
            n,
            q: set.limbs[0],
            primitive_root: set.primitive_root,
            sigma: set.sigma(),
            set,
        };
        p.validate();
        p
    }

    /// The content-addressed id of this instance's parameter set.
    /// Set-level only: it does NOT include the ring degree, so it
    /// must never be used to decide whether two ciphertexts are
    /// compatible — that is [`RlweParams::identity`]'s job.
    ///
    /// The stored id is re-verified against the set's contents here,
    /// never handed out on trust: `ParamSet::assert_id_current` runs
    /// at this choke point, which the id consumers flow through
    /// (`RnsParams::new` hashing limb ids into the configuration id,
    /// the node/midnight surfaces). Same pattern as
    /// `gadget_decompose`'s exactness assert. Compatibility between
    /// ciphertexts and params is decided by `identity`, not this id.
    pub fn set_id(&self) -> u64 {
        self.set.assert_id_current();
        self.set.id
    }

    /// The versioned set this instance belongs to.
    pub fn set(&self) -> &ParamSet {
        &self.set
    }

    /// Full parameter identity (SOL-UMBRA-01): FNV-1a over the set id
    /// AND every concrete cryptographic parameter of this instance —
    /// ring degree `n`, modulus `q`, primitive root, and the sigma
    /// bit pattern. Two `RlweParams` that differ in any of those
    /// values have different identities, including two instances of
    /// the same set at different ring degrees. This is the value
    /// ciphertexts are stamped with and compatibility checks compare.
    /// Like the set id it is a content address, not a cryptographic
    /// commitment.
    pub fn identity(&self) -> u64 {
        let mut h: u64 = 14_695_981_039_346_656_037;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(1_099_511_628_211);
            }
        };
        mix(&self.set.id.to_le_bytes());
        mix(&(self.n as u64).to_le_bytes());
        mix(&self.q.to_le_bytes());
        mix(&self.primitive_root.to_le_bytes());
        mix(&self.sigma.to_bits().to_le_bytes());
        h
    }

    /// Rebuild concrete parameters from trait values (the backend
    /// seam: `CpuNtt`, the CUDA prep path). If (q, root, sigma) match
    /// a registered set exactly, that set is used. Otherwise the
    /// values are carried by an ad-hoc, unregistered version-0 set
    /// whose id is the honest content address of the given values —
    /// the reconstruction never panics on an unregistered modulus and
    /// never silently aliases one to a registered set. Construction
    /// still validates that the values support a negacyclic NTT at
    /// `n` (see `validate`), so an unusable combination fails loudly
    /// here rather than computing garbage downstream.
    pub fn reconstruct(n: usize, q: u64, primitive_root: u64, sigma: f64) -> Self {
        let set = match ParamSet::try_for_modulus(q) {
            Some(registered)
                if registered.primitive_root == primitive_root
                    && registered.sigma() == sigma =>
            {
                registered
            }
            _ => ParamSet::new(0, vec![q], primitive_root, sigma),
        };
        Self::with_set(n, set)
    }

    /// Ring degree N (mirrors `LatticeParams::n` so callers do not
    /// need the trait in scope for field-shaped reads).
    pub fn n(&self) -> usize {
        self.n
    }

    /// Prime modulus q (mirrors `LatticeParams::q`).
    pub fn q(&self) -> u64 {
        self.q
    }

    /// Smallest primitive root of q (mirrors `LatticeParams`).
    pub fn primitive_root(&self) -> u64 {
        self.primitive_root
    }

    /// Gaussian error standard deviation (mirrors `LatticeParams`).
    pub fn sigma(&self) -> f64 {
        self.sigma
    }

    /// Fail fast if the parameters cannot support a negacyclic NTT:
    /// we need a primitive 2N-th root of unity modulo q. Also fails if
    /// the instance's fields have desynced from the parameter set it
    /// claims to belong to — `RlweParams` fields are public and two
    /// backends rebuild instances by struct literal (CpuNtt, the CUDA
    /// prep path), bypassing `with_set`'s derivations, so coherence
    /// with the carried set is a checked invariant, not an assumption.
    pub fn validate(&self) {
        self.set.assert_id_current();
        assert_eq!(
            self.set.limbs.len(),
            1,
            "RlweParams carries a single-limb set"
        );
        assert_eq!(
            self.q, self.set.limbs[0],
            "modulus desynced from parameter set"
        );
        // Intrinsic sanity before the remaining desync checks: a
        // backend rebuild (CpuNtt / CUDA prep) that supplies a root
        // which is not a primitive 2N-th root at all must be rejected
        // for that reason — the intrinsic defect — not for disagreeing
        // with the set's root, which it also does. (The merged #45/#47
        // combination fired "primitive root desynced" here first and
        // left main's suite red; the modulus desync stays first
        // because every check below is computed modulo q.)
        assert!(self.n.is_power_of_two());
        assert_eq!((self.q - 1) % (2 * self.n as u64), 0, "2N must divide q-1");
        let psi = crate::ntt::negacyclic_twist_root(self);
        assert!(
            crate::modarith::has_exact_order(psi, 2 * self.n as u64, self.q),
            "twist root must have exact order 2N"
        );
        assert_eq!(
            self.primitive_root, self.set.primitive_root,
            "primitive root desynced from parameter set"
        );
        // Intrinsic sigma sanity before the sigma desync check, for
        // the same reason as the root ordering above: a zero/NaN sigma
        // written straight into the public fields must be rejected as
        // the intrinsic defect it is, not as a desync from the set
        // (which it also is). A finite positive sigma the set does not
        // carry still fails the desync check immediately after.
        assert!(
            self.sigma.is_finite() && self.sigma > 0.0,
            "sigma must be finite and positive, got {}",
            self.sigma
        );
        assert_eq!(
            self.sigma.to_bits(),
            self.set.sigma_bits,
            "sigma desynced from parameter set"
        );
    }
}

impl LatticeParams for RlweParams {
    fn n(&self) -> usize {
        self.n
    }
    fn q(&self) -> u64 {
        self.q
    }
    fn primitive_root(&self) -> u64 {
        self.primitive_root
    }
    fn sigma(&self) -> f64 {
        self.sigma
    }
}

/// A backend that can multiply polynomials in R_q. This is the seam where
/// Phase 2 plugs in CUDA: `umbra-cuda` provides another implementation of
/// this trait, and no application code above it changes.
pub trait NttBackend {
    fn name(&self) -> &'static str;
    /// Negacyclic product a * b mod (X^N + 1, q).
    fn poly_mul(&self, params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Poly;
}

/// Packs a plaintext message into ring coefficients and back. Swapping the
/// packer changes the encoding (binary, ternary, byte-packed, ...) without
/// touching encryption.
pub trait CiphertextPacker {
    fn pack(&self, params: &dyn LatticeParams, message: &[u8]) -> Poly;
    fn unpack(&self, params: &dyn LatticeParams, coeffs: &Poly) -> Vec<u8>;
}

/// Default packer: one message bit per coefficient, encoded at delta = q/2
/// at encryption time (packing itself stores the raw 0/1 coefficients).
#[derive(Clone, Debug, Default)]
pub struct BinaryPacker;

impl CiphertextPacker for BinaryPacker {
    fn pack(&self, params: &dyn LatticeParams, message: &[u8]) -> Poly {
        assert!(
            message.len() <= params.n(),
            "message longer than ring degree"
        );
        let mut coeffs = vec![0u64; params.n()];
        for (i, &bit) in message.iter().enumerate() {
            assert!(bit <= 1, "BinaryPacker takes bits, got {bit}");
            coeffs[i] = bit as u64;
        }
        Poly::new(coeffs, params.q())
    }

    fn unpack(&self, params: &dyn LatticeParams, coeffs: &Poly) -> Vec<u8> {
        // Release-active, like pack's own checks above: a Poly of any
        // length is constructible through the public API, and a debug-only
        // guard would let a release build silently hand back a truncated
        // or oversized bit vector as if it were a ring element.
        assert_eq!(
            coeffs.len(),
            params.n(),
            "unpack expects exactly the ring degree of coefficients"
        );
        coeffs.iter().map(|&c| c as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn param_set_rejects_nan_sigma() {
        // Previously silent: the content id bound the NaN faithfully,
        // minting a verifiable set whose encryptions are all noiseless.
        let _ = ParamSet::new(99, vec![RlweParams::Q], RlweParams::PRIMITIVE_ROOT, f64::NAN);
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn param_set_rejects_zero_sigma() {
        let _ = ParamSet::new(99, vec![RlweParams::Q], RlweParams::PRIMITIVE_ROOT, 0.0);
    }

    #[test]
    #[should_panic(expected = "sigma must be finite and positive")]
    fn rlwe_params_validate_rejects_zero_sigma() {
        // RlweParams fields are public, so a bad sigma can be written
        // directly; validate() is the documented gate and must judge it.
        let mut p = RlweParams::new(1024);
        p.sigma = 0.0;
        p.validate();
    }

    #[test]
    fn all_supported_sizes_validate() {
        for n in [1024, 2048, 4096] {
            let p = RlweParams::new(n);
            assert_eq!(p.n(), n);
            assert_eq!(p.delta(), RlweParams::Q / 2);
        }
    }

    #[test]
    fn packer_roundtrip() {
        let p = RlweParams::new(1024);
        let msg = vec![1u8, 0, 1, 1, 0, 1];
        let packed = BinaryPacker.pack(&p, &msg);
        let out = BinaryPacker.unpack(&p, &packed);
        assert_eq!(&out[..msg.len()], &msg[..]);
    }

    #[test]
    #[should_panic(expected = "unpack expects exactly the ring degree")]
    fn packer_unpack_rejects_wrong_length() {
        // A Poly of any length is constructible through the public API;
        // unpack's length contract must hold in release builds too, not
        // only under debug assertions. (This test only discriminates in
        // --release: in debug builds the old debug_assert also panicked.)
        let p = RlweParams::new(1024);
        let short = Poly::new(vec![0u64; 5], p.q());
        let _ = BinaryPacker.unpack(&p, &short);
    }

    #[test]
    fn registered_set_ids_verify_against_contents() {
        // The honest path: every constructor-minted set's stored id is
        // exactly the content address of its fields.
        for set in [ParamSet::v1(), ParamSet::v2(), ParamSet::for_modulus(RlweParams::Q2)] {
            assert_eq!(set.computed_id(), set.id);
            set.assert_id_current();
        }
    }

    #[test]
    #[should_panic(expected = "parameter set id does not match its contents")]
    fn forged_set_id_rejected_by_with_set() {
        // Public fields: relabelling v1's contents with v2's id is one
        // assignment. Before this gate, with_set derived q/root/sigma
        // from the v1 fields while set_id() reported v2 — a ciphertext
        // minted under the result would have passed params_match
        // against genuine v2 params and been silently mis-decoded.
        let mut forged = ParamSet::v1();
        forged.id = ParamSet::v2().id;
        let _ = RlweParams::with_set(1024, forged);
    }

    #[test]
    #[should_panic(expected = "parameter set id does not match its contents")]
    fn forged_set_id_rejected_at_set_id() {
        // A struct-literal RlweParams (the shape both backends rebuild)
        // carrying a relabelled set: the choke-point check in set_id()
        // must fire even though with_set never ran.
        let mut forged = ParamSet::v1();
        forged.id ^= 1;
        let p = RlweParams {
            n: 1024,
            q: RlweParams::Q,
            primitive_root: RlweParams::PRIMITIVE_ROOT,
            sigma: 3.2,
            set: forged,
        };
        let _ = p.set_id();
    }

    #[test]
    #[should_panic(expected = "modulus desynced from parameter set")]
    fn desynced_modulus_fails_validate() {
        // Literal construction pairing the v2 modulus with the v1 set:
        // validate() must name the desync instead of blessing params
        // whose set_id() claims v1 while arithmetic runs mod q2.
        let p = RlweParams {
            n: 1024,
            q: RlweParams::Q2,
            primitive_root: RlweParams::PRIMITIVE_ROOT,
            sigma: 3.2,
            set: ParamSet::v1(),
        };
        p.validate();
    }

    #[test]
    #[should_panic(expected = "sigma desynced from parameter set")]
    fn desynced_sigma_fails_validate() {
        // The CpuNtt/CUDA rebuild shape: trait-reported sigma paired
        // with a registered set. A sigma the set does not carry must
        // fail validate(), not ride along under the set's id.
        let p = RlweParams {
            n: 1024,
            q: RlweParams::Q,
            primitive_root: RlweParams::PRIMITIVE_ROOT,
            sigma: 10.0,
            set: ParamSet::v1(),
        };
        p.validate();
    }

    #[test]
    fn set_ids_are_stable_and_distinct() {
        // Content addressing: same values -> same id across constructions,
        // different values -> different id; v1 values unchanged.
        assert_eq!(ParamSet::v1().id, ParamSet::v1().id);
        assert_ne!(ParamSet::v1().id, ParamSet::v2().id);
        assert_eq!(ParamSet::v1().limbs, vec![RlweParams::Q]);
        assert_eq!(ParamSet::v2().limbs, vec![RlweParams::Q2]);
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        assert_eq!(p1.set_id(), ParamSet::v1().id);
        assert_eq!(p2.set_id(), ParamSet::v2().id);
        assert_ne!(p1.set_id(), p2.set_id());
    }

    #[test]
    fn v1_and_v2_coexist_and_cross_set_reads_are_rejected() {
        // Step 1 acceptance: two sets coexist in one run, and a
        // ciphertext created under one is rejected — not mis-decoded —
        // when read under the other.
        use crate::rlwe::{decrypt, encrypt, keygen, params_match};
        use crate::rng::Rng;
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0007);
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct1 = encrypt(&p1, &crate::ntt::CpuNtt, &sk1, &msg, &mut rng);
        let ct2 = encrypt(&p2, &crate::ntt::CpuNtt, &sk2, &msg, &mut rng);
        assert!(params_match(&ct1, &p1));
        assert!(params_match(&ct2, &p2));
        assert!(!params_match(&ct1, &p2), "v1 ct must not match v2 params");
        assert!(!params_match(&ct2, &p1), "v2 ct must not match v1 params");
        assert_eq!(&decrypt(&p1, &crate::ntt::CpuNtt, &sk1, &ct1)[..64], &msg[..]);
        assert_eq!(&decrypt(&p2, &crate::ntt::CpuNtt, &sk2, &ct2)[..64], &msg[..]);
    }

    #[test]
    #[should_panic(expected = "across parameter sets")]
    fn cross_set_add_panics() {
        use crate::rlwe::{ct_add, encrypt, keygen};
        use crate::rng::Rng;
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0008);
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let ct1 = encrypt(&p1, &crate::ntt::CpuNtt, &sk1, &[1], &mut rng);
        let ct2 = encrypt(&p2, &crate::ntt::CpuNtt, &sk2, &[1], &mut rng);
        let _ = ct_add(&ct1, &ct2);
    }
}
