//! UMBRA core — Phase 1 CPU reference implementation.
//!
//! Unified Modular Bootstrapping & Ring-Lattice Acceleration.
//!
//! This crate implements, from scratch and with no external dependencies:
//! modular arithmetic over Z_q, a forward/inverse NTT with the negacyclic
//! twist for R_q = Z_q[X]/(X^N + 1), RLWE encryption / decryption with
//! homomorphic addition and plaintext scalar multiplication, and the
//! matching LWE layer (single-bit ciphertexts, plus RLWE -> LWE sample
//! extraction) the blueprint's TFHE side runs on.
//!
//! HONEST STATUS: teaching / reference parameters only (see `params`).
//! No security level is claimed, the PRNG used by the encrypt paths is
//! deterministic and is NOT a CSPRNG (a production CSPRNG + CDT sampler
//! exists in `sampler`, U5 step 4, not yet wired into those paths), and
//! there is no bootstrapping, no ciphertext-ciphertext multiplication,
//! and no GPU code in this crate. See the repository README and
//! docs/ARCHITECTURE_CRITIQUE.md before believing anything stronger
//! than "the math in the tests checks out".

pub mod lwe;
pub mod modarith;
pub mod ntt;
pub mod params;
pub mod pbs;
pub mod poly;
pub mod rgsw;
pub mod rlwe;
pub mod rng;
pub mod rns;
pub mod sampler;

pub use lwe::{
    extract_lwe_sample, gadget_decompose, key_switch, key_switch_keygen, lwe_add, lwe_decrypt,
    lwe_encrypt, lwe_encrypt_value, lwe_keygen, lwe_noise_estimate, lwe_scalar_mul, GadgetParams,
    KeySwitchKey, LweCiphertext, LweParams, LweSecretKey,
};
pub use ntt::CpuNtt;
pub use params::{
    BinaryPacker, CiphertextPacker, LatticeParams, NttBackend, ParamSet, RlweParams,
};
pub use rns::{rns_poly_mul, RnsParams, RnsPoly};
pub use poly::Poly;
pub use rgsw::{
    cmux, constant_poly, decompose_poly, external_product, monomial, rgsw_encrypt, RgswCiphertext,
};
pub use rlwe::{
    ct_add, ct_scalar_mul, decrypt, encrypt, encrypt_raw_poly, keygen, noise_estimate,
    params_match, RlweCiphertext, SecretKey,
};
pub use rng::Rng;
pub use sampler::{CdtGaussian, ChaCha20Rng, ProductionRng, RandomSource, SamplerError};
