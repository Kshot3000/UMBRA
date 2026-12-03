//! Bridge types between a Midnight Compact contract and an off-chain
//! UMBRA worker — the Rust side of the blueprint's Commit / Compute /
//! Settle flow.
//!
//! HONEST LIMITS (Phase 1):
//! * There is **no Compact contract in this repository yet**, and Compact
//!   has no FHE ciphertext types — which is exactly why this design is
//!   hash-only on-chain (see below).
//! * [`ciphertext_commitment`] uses `std`'s `DefaultHasher` (SipHash).
//!   It is a **placeholder for wiring and tests, NOT a cryptographic
//!   commitment and NOT a ZK proof**. A real deployment needs a proper
//!   hash (e.g. SHA-256 / Poseidon-style, matching whatever the Compact
//!   contract and indexer actually use) chosen in Phase 4.
//! * Nothing here talks to a chain, an indexer, or a proof server.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use umbra_core::RlweCiphertext;

/// Serialise a ciphertext deterministically (little-endian coefficients,
/// `a` then `b`, then the parameter-set id) for hashing / transport.
/// The id is part of the bytes, so the same coefficients under two
/// parameter sets serialise — and commit — differently (U5 step 1).
pub fn ciphertext_bytes(ct: &RlweCiphertext) -> Vec<u8> {
    let mut out = Vec::with_capacity((ct.a.len() + ct.b.len()) * 8 + 8);
    for c in ct.a.iter().chain(ct.b.iter()) {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&ct.params_id.to_le_bytes());
    out
}

/// Placeholder ciphertext commitment: a 64-bit hash of the serialised
/// ciphertext plus a domain tag. See module docs — NOT cryptographic.
pub fn ciphertext_commitment(ct: &RlweCiphertext) -> u64 {
    let mut h = DefaultHasher::new();
    "umbra-v1-placeholder-commitment".hash(&mut h);
    ciphertext_bytes(ct).hash(&mut h);
    h.finish()
}

/// Commit (on-chain, Phase 4): a user submits only this — a commitment to
/// their ciphertext, never the plaintext, and (by design) the ciphertext
/// itself lives off-chain because a length-N RLWE ciphertext is far too
/// large and has no representation in Compact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRequest {
    pub job_id: String,
    pub ciphertext_commitment: u64,
    /// Length in coefficients of each ciphertext polynomial (N).
    pub ring_degree: usize,
    /// Parameter-set id the committed ciphertext was made under (U5
    /// step 1): a commitment names its exact parameter set.
    pub params_id: u64,
}

/// Compute (off-chain): a worker pulls a job like this. `operation` is a
/// deliberately small vocabulary for Phase 4's first demo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeJob {
    pub job_id: String,
    pub operation: Operation,
    /// Commitments of the input ciphertexts the worker must fetch
    /// off-chain and check before computing.
    pub input_commitments: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Add two ciphertexts (Phase 4 demo: tally encrypted bids).
    Add,
    /// Multiply a ciphertext by a public small scalar.
    ScalarMul(i64),
}

/// Settle (on-chain, Phase 4): the worker posts back only the output
/// commitment plus an execution attestation string. NOTE: Phase 1 has no
/// verifiable-execution proof — see docs/ARCHITECTURE_CRITIQUE.md for why
/// "ZK proof of correct FHE evaluation" is research-hard and what the
/// honest v1 substitute is (attestation + spot-check / re-execution).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettleResponse {
    pub job_id: String,
    pub output_commitment: u64,
    /// Free-text attestation, e.g. "worker <id>, backend cpu-reference-ntt".
    /// Unverified in Phase 1.
    pub attestation: String,
}

impl ComputeJob {
    pub fn settle_for(
        &self,
        output: &RlweCiphertext,
        attestation: impl Into<String>,
    ) -> SettleResponse {
        SettleResponse {
            job_id: self.job_id.clone(),
            output_commitment: ciphertext_commitment(output),
            attestation: attestation.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::{encrypt, keygen, CpuNtt, RlweParams, Rng};

    #[test]
    fn commitment_is_deterministic_and_input_sensitive() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(11);
        let sk = keygen(&params, &mut rng);
        let ct1 = encrypt(&params, &CpuNtt, &sk, &[1, 0, 1], &mut rng);
        let ct2 = encrypt(&params, &CpuNtt, &sk, &[1, 0, 1], &mut rng);
        assert_eq!(ciphertext_commitment(&ct1), ciphertext_commitment(&ct1));
        // Different randomness -> different ciphertext -> different commitment.
        assert_ne!(ciphertext_commitment(&ct1), ciphertext_commitment(&ct2));

        let job = ComputeJob {
            job_id: "demo-1".into(),
            operation: Operation::Add,
            input_commitments: vec![ciphertext_commitment(&ct1)],
        };
        let settle = job.settle_for(&ct2, "test");
        assert_eq!(settle.job_id, "demo-1");
        assert_eq!(settle.output_commitment, ciphertext_commitment(&ct2));
    }

    #[test]
    fn commitment_names_the_parameter_set() {
        // U5 step 1: the same message under v1 and v2 must commit
        // differently — a commitment names its exact parameter set.
        use umbra_core::{ParamSet, RlweParams};
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        let mut rng = Rng::from_seed(12);
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let ct1 = encrypt(&p1, &CpuNtt, &sk1, &[1, 0, 1], &mut rng);
        let ct2 = encrypt(&p2, &CpuNtt, &sk2, &[1, 0, 1], &mut rng);
        assert_ne!(ciphertext_bytes(&ct1), ciphertext_bytes(&ct2));
        assert_ne!(ciphertext_commitment(&ct1), ciphertext_commitment(&ct2));
    }
}
