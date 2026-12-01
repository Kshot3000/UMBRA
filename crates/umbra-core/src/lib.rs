//! UMBRA core — Phase 1 CPU reference implementation.
//!
//! Unified Modular Bootstrapping & Ring-Lattice Acceleration.
//!
//! This crate implements, from scratch and with no external dependencies:
//! modular arithmetic over Z_q, a forward/inverse NTT with the negacyclic
//! twist for R_q = Z_q[X]/(X^N + 1), and RLWE encryption / decryption with
//! homomorphic addition and plaintext scalar multiplication.
//!
//! HONEST STATUS: teaching / reference parameters only (see `params`).
//! No security level is claimed, the PRNG is deterministic and is NOT a
//! CSPRNG, and there is no bootstrapping, no ciphertext-ciphertext
//! multiplication, and no GPU code in this crate. See the repository
//! README and docs/ARCHITECTURE_CRITIQUE.md before believing anything
//! stronger than "the math in the tests checks out".

pub mod modarith;
pub mod ntt;
pub mod params;
pub mod poly;
pub mod rlwe;
pub mod rng;

pub use ntt::CpuNtt;
pub use params::{BinaryPacker, CiphertextPacker, LatticeParams, NttBackend, RlweParams};
pub use poly::Poly;
pub use rlwe::{
    ct_add, ct_scalar_mul, decrypt, encrypt, keygen, noise_estimate, RlweCiphertext, SecretKey,
};
pub use rng::Rng;
