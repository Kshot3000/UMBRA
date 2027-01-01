//! UMBRA Veil: an untrusted machine helps with a Midnight proof, and learns
//! nothing about what is being proved.
//!
//! Most of a small prover's time goes into commitments, and a commitment is a
//! linear map `C(s) = Σ sᵢ·Gᵢ` of the secret numbers `s` over public points.
//! So the prover splits `s = r + (s − r)` with fresh random `r`, has each half
//! committed to elsewhere, and adds the two answers. Each half on its own is a
//! list of uniformly random numbers.
//!
//! The prover is Midnight's released one, unmodified: [`scheme::Veiled`]
//! replaces only its commitment scheme. Proofs are ordinary Midnight proofs.
//!
//! The README says what this protects, what it does not, and what it costs.

#[cfg(target_family = "wasm")]
pub mod browser;
#[cfg(feature = "cuda")]
pub mod cuda;
pub mod engine;
#[cfg(feature = "net")]
pub mod net;
pub mod plan;
pub mod prove;
pub mod scheme;
pub mod share;
#[cfg(feature = "net")]
pub mod web;
pub mod wire;

/// The scalar field of BLS12-381, where the secret numbers live.
pub type Fq = midnight_curves::Fq;
/// The group the commitments live in.
pub type G1 = midnight_curves::G1Projective;
/// The public points every prover and helper shares.
pub type Srs = midnight_proofs::poly::kzg::params::ParamsKZG<midnight_curves::Bls12>;
/// Midnight's own commitment scheme.
pub type Stock = midnight_proofs::poly::kzg::KZGCommitmentScheme<midnight_curves::Bls12>;
