//! Bridge types between a Midnight Compact contract and an off-chain
//! UMBRA worker — the Rust side of the blueprint's Commit / Compute /
//! Settle flow.
//!
//! Phase 4 (U6) adds the off-chain bridge prototype: [`commit_for`]
//! builds a [`CommitRequest`] from a ciphertext, [`execute_job`] is the
//! worker step — it re-verifies every input commitment before computing
//! and returns the output ciphertext with its [`SettleResponse`] — and
//! the tally encoding below shapes both into an addition-only Silent
//! Gavel tally demo (`umbra-node`'s `umbra-tally-demo` binary).
//!
//! HONEST LIMITS:
//! * The Compact side is `contracts/umbra-tally.compact` — a hash-only
//!   job board that compiles with the Compact toolchain (see
//!   `docs/evidence/u6.md`) but is **not deployed to any network**, and
//!   Compact has no FHE ciphertext types — which is exactly why this
//!   design is hash-only on-chain (see below).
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
    let mut out = Vec::with_capacity((ct.a().len() + ct.b().len()) * 8 + 8);
    for c in ct.a().iter().chain(ct.b().iter()) {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&ct.params_id().to_le_bytes());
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

/// Commit step: build the on-chain-shaped [`CommitRequest`] for one
/// ciphertext under `job_id`. Only the placeholder commitment, the ring
/// degree and the parameter-set id leave the client — never the
/// plaintext, and the ciphertext itself stays off-chain.
pub fn commit_for(job_id: impl Into<String>, ct: &RlweCiphertext) -> CommitRequest {
    CommitRequest {
        job_id: job_id.into(),
        ciphertext_commitment: ciphertext_commitment(ct),
        ring_degree: ct.ring_degree(),
        params_id: ct.params_id(),
    }
}

/// Why a worker refused a job. A refused job is never computed around:
/// the bridge's whole value is that settlement only follows verified
/// inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeError {
    /// The job names no inputs, or the worker was handed a different
    /// number of ciphertexts than the job commits to.
    InputCountMismatch { committed: usize, supplied: usize },
    /// Input `index`'s recomputed commitment differs from the
    /// commitment the job carries — the worker was handed a ciphertext
    /// other than the one that was committed.
    CommitmentMismatch { index: usize },
    /// Inputs were made under more than one parameter set. Mixing sets
    /// is a defect (the core layer panics on it); the bridge rejects it
    /// as an error instead.
    ParamsMismatch { first: u64, other: u64 },
    /// Inputs span more than one ring degree. Checked explicitly,
    /// before any arithmetic (SOL-UMBRA-01): a mixed-degree job used
    /// to pass the commitment and parameter-set checks and then panic
    /// inside the core layer's polynomial addition. The bridge now
    /// refuses it as an error — even for a hand-forged ciphertext
    /// whose stamped identity collides with the other inputs'.
    RingDegreeMismatch { first: usize, other: usize },
    /// Inputs were built over more than one polynomial modulus.
    /// Checked explicitly, before any arithmetic (SOL-UMBRA-01): the
    /// parameter-set id is a caller-supplied stamp, so two inputs can
    /// share a stamp and a ring degree while carrying polynomials
    /// over different moduli — such a job used to pass verification
    /// and then panic inside `Poly::add`'s modulus check. The bridge
    /// now refuses it as a typed error.
    ModulusMismatch { first: u64, other: u64 },
    /// `ScalarMul` is defined over exactly one input ciphertext.
    ScalarMulArity { supplied: usize },
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeError::InputCountMismatch { committed, supplied } => write!(
                f,
                "job commits to {committed} inputs but worker was handed {supplied}"
            ),
            BridgeError::CommitmentMismatch { index } => write!(
                f,
                "input {index}: recomputed commitment does not match the committed one"
            ),
            BridgeError::ParamsMismatch { first, other } => write!(
                f,
                "inputs span parameter sets {first:#x} and {other:#x}"
            ),
            BridgeError::RingDegreeMismatch { first, other } => write!(
                f,
                "inputs span ring degrees {first} and {other}"
            ),
            BridgeError::ModulusMismatch { first, other } => write!(
                f,
                "inputs span polynomial moduli {first} and {other}"
            ),
            BridgeError::ScalarMulArity { supplied } => {
                write!(f, "scalar-mul job needs exactly 1 input, got {supplied}")
            }
        }
    }
}

impl std::error::Error for BridgeError {}

fn operation_name(op: &Operation) -> String {
    match op {
        Operation::Add => "add".to_string(),
        Operation::ScalarMul(k) => format!("scalar-mul({k})"),
    }
}

/// Compute step (off-chain worker): verify, then compute, then settle.
///
/// Verification, before any arithmetic: the supplied ciphertexts must
/// number exactly the job's committed inputs, each one's recomputed
/// placeholder commitment must equal the committed one, all inputs
/// must share one ring degree, and all inputs must share one full
/// parameter identity. The ring-degree check is explicit and comes
/// before the identity check (SOL-UMBRA-01): a ciphertext's stamped
/// identity is caller-supplied data, so a forged stamp must not be
/// able to carry a mixed-degree job past verification into the core
/// layer, where polynomial addition would panic. The attestation then
/// names the worker, the operation, every input commitment, the
/// parameter-set id and the backend that executed — it is an
/// attestation, not a proof (see the module docs), and it says so in
/// its own text.
pub fn execute_job(
    job: &ComputeJob,
    inputs: &[RlweCiphertext],
    worker_id: &str,
    backend_name: &str,
) -> Result<(RlweCiphertext, SettleResponse), BridgeError> {
    use umbra_core::{ct_add, ct_scalar_mul};
    if inputs.is_empty() || inputs.len() != job.input_commitments.len() {
        return Err(BridgeError::InputCountMismatch {
            committed: job.input_commitments.len(),
            supplied: inputs.len(),
        });
    }
    for (index, ct) in inputs.iter().enumerate() {
        if ciphertext_commitment(ct) != job.input_commitments[index] {
            return Err(BridgeError::CommitmentMismatch { index });
        }
    }
    let ring_degree = inputs[0].ring_degree();
    for ct in &inputs[1..] {
        if ct.ring_degree() != ring_degree {
            return Err(BridgeError::RingDegreeMismatch {
                first: ring_degree,
                other: ct.ring_degree(),
            });
        }
    }
    let params_id = inputs[0].params_id();
    for ct in &inputs[1..] {
        if ct.params_id() != params_id {
            return Err(BridgeError::ParamsMismatch {
                first: params_id,
                other: ct.params_id(),
            });
        }
    }
    // The stamp is caller-supplied data, so it cannot vouch for the
    // polynomials' actual modulus: check the moduli the polynomials
    // themselves carry (SOL-UMBRA-01). A forged-stamp input over a
    // foreign modulus is refused here as a typed error instead of
    // reaching `Poly::add`'s modulus assertion during the fold.
    let modulus = inputs[0].a().q();
    for ct in inputs {
        if ct.a().q() != modulus || ct.b().q() != modulus {
            return Err(BridgeError::ModulusMismatch {
                first: modulus,
                other: if ct.a().q() != modulus {
                    ct.a().q()
                } else {
                    ct.b().q()
                },
            });
        }
    }
    let output = match &job.operation {
        Operation::Add => inputs[1..].iter().fold(inputs[0].clone(), |acc, ct| ct_add(&acc, ct)),
        Operation::ScalarMul(k) => {
            if inputs.len() != 1 {
                return Err(BridgeError::ScalarMulArity { supplied: inputs.len() });
            }
            ct_scalar_mul(&inputs[0], *k)
        }
    };
    let input_list = job
        .input_commitments
        .iter()
        .map(|c| format!("{c:#018x}"))
        .collect::<Vec<_>>()
        .join(",");
    let attestation = format!(
        "worker {worker_id}; op={}; inputs=[{input_list}]; params_id={params_id:#018x}; \
         backend={backend_name}; commitment=placeholder-hash-not-a-proof; \
         attestation-not-a-proof",
        operation_name(&job.operation)
    );
    let settle = job.settle_for(&output, attestation);
    Ok((output, settle))
}

// ---------------------------------------------------------------------
// Addition-only tally encoding (Silent Gavel tally demo).
//
// The core scheme's native plaintext space is (Z/2)^N at scale q/2, in
// which RLWE addition is XOR — useless for a tally. The tally therefore
// uses `encrypt_raw_poly` with a much smaller scale, S = q / 4096: a
// contribution `v` is encrypted as the polynomial S*v in coefficient 0.
// Ciphertext addition then adds the scaled values exactly, and the
// total is recovered by rounding the phase's coefficient 0 back down
// by S. The encoding is unambiguous while S*total stays below q/2,
// i.e. total < ~2048 for the Phase 1 sets; `tally_max_total` computes
// the exact bound per parameter set and both directions assert it.
// Noise is the sum of the contributions' fresh noises (sigma = 3.2
// each) — orders of magnitude below S/2 at any tally size this bound
// permits. Scope limit, stated plainly: this tallies; it does not
// select a winner, compare bids, or enforce a reserve.
// ---------------------------------------------------------------------

/// Scale divisor for the tally encoding: S = q / TALLY_SCALE_DIVISOR.
pub const TALLY_SCALE_DIVISOR: u64 = 4096;

/// The tally scale S for a parameter set.
pub fn tally_scale(params: &umbra_core::RlweParams) -> u64 {
    params.q() / TALLY_SCALE_DIVISOR
}

/// Largest total the tally encoding represents unambiguously:
/// S * total < q/2 must hold, so total <= (q/2 - 1) / S.
pub fn tally_max_total(params: &umbra_core::RlweParams) -> u64 {
    (params.q() / 2 - 1) / tally_scale(params)
}

/// Encrypt one tally contribution (a non-negative count or amount).
/// Panics if the value alone exceeds the encoding's bound — a tally
/// that cannot be represented must never be silently wrapped.
pub fn encrypt_tally<B: umbra_core::NttBackend>(
    params: &umbra_core::RlweParams,
    backend: &B,
    sk: &umbra_core::SecretKey,
    value: u64,
    rng: &mut umbra_core::Rng,
) -> RlweCiphertext {
    assert!(
        value <= tally_max_total(params),
        "tally value {value} exceeds encoding bound {}",
        tally_max_total(params)
    );
    let mut coeffs = vec![0u64; params.n()];
    coeffs[0] = tally_scale(params) * value;
    let plain = umbra_core::Poly::new(coeffs, params.q());
    umbra_core::encrypt_raw_poly(params, backend, sk, &plain, rng)
}

/// Decrypt a tally ciphertext to its exact total. Panics if the phase
/// coefficient is outside the representable range (a wrapped or foreign
/// ciphertext) rather than returning a plausible-looking wrong number.
pub fn decrypt_tally<B: umbra_core::NttBackend>(
    params: &umbra_core::RlweParams,
    backend: &B,
    sk: &umbra_core::SecretKey,
    ct: &RlweCiphertext,
) -> u64 {
    assert!(
        umbra_core::params_match(ct, params),
        "tally ciphertext was not made under these parameters"
    );
    let scale = tally_scale(params) as i64;
    let v = umbra_core::rlwe::phase(params, backend, sk, ct);
    let c = umbra_core::modarith::centred(v.as_slice()[0], params.q());
    if c < 0 {
        // A zero total with negative noise is the only legitimate
        // negative reading, and only within half a scale step of 0.
        assert!(
            c.unsigned_abs() < (scale as u64) / 2,
            "tally phase coefficient {c} is out of range"
        );
        return 0;
    }
    let total = (c as u64 + (scale as u64) / 2) / (scale as u64);
    assert!(
        total <= tally_max_total(params),
        "tally total {total} exceeds encoding bound {}",
        tally_max_total(params)
    );
    total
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
    fn tally_flow_end_to_end_decrypts_to_exact_sum() {
        // U6 correctness gate: commit -> compute -> settle over the
        // bridge API, and the settled output decrypts to the exact
        // integer sum of the contributions' plaintexts.
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(21);
        let sk = keygen(&params, &mut rng);
        let contributions = [120u64, 85, 240, 60];
        let cts: Vec<_> = contributions
            .iter()
            .map(|&v| encrypt_tally(&params, &CpuNtt, &sk, v, &mut rng))
            .collect();
        let commits: Vec<_> = cts
            .iter()
            .map(|ct| commit_for("gavel-tally-1", ct))
            .collect();
        for c in &commits {
            assert_eq!(c.ring_degree, 1024);
            assert_eq!(c.params_id, params.identity());
        }
        let job = ComputeJob {
            job_id: "gavel-tally-1".into(),
            operation: Operation::Add,
            input_commitments: commits.iter().map(|c| c.ciphertext_commitment).collect(),
        };
        let (output, settle) = execute_job(&job, &cts, "u6-test", "cpu-reference-ntt")
            .expect("verified inputs must execute");
        // Settlement commitment recomputes from the output bytes.
        assert_eq!(settle.output_commitment, ciphertext_commitment(&output));
        assert!(settle.attestation.contains("params_id="));
        assert!(settle.attestation.contains("attestation-not-a-proof"));
        let total = decrypt_tally(&params, &CpuNtt, &sk, &output);
        assert_eq!(total, contributions.iter().sum::<u64>());
    }

    #[test]
    fn worker_rejects_a_swapped_input() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(22);
        let sk = keygen(&params, &mut rng);
        let ct_a = encrypt_tally(&params, &CpuNtt, &sk, 10, &mut rng);
        let ct_b = encrypt_tally(&params, &CpuNtt, &sk, 20, &mut rng);
        let ct_evil = encrypt_tally(&params, &CpuNtt, &sk, 99, &mut rng);
        let job = ComputeJob {
            job_id: "gavel-tally-2".into(),
            operation: Operation::Add,
            input_commitments: vec![ciphertext_commitment(&ct_a), ciphertext_commitment(&ct_b)],
        };
        let err = execute_job(&job, &[ct_a, ct_evil], "u6-test", "cpu-reference-ntt")
            .expect_err("a ciphertext other than the committed one must be refused");
        assert_eq!(err, BridgeError::CommitmentMismatch { index: 1 });
    }

    #[test]
    fn worker_rejects_mixed_parameter_sets_and_empty_jobs() {
        use umbra_core::ParamSet;
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        let mut rng = Rng::from_seed(23);
        let sk1 = keygen(&p1, &mut rng);
        let sk2 = keygen(&p2, &mut rng);
        let ct1 = encrypt_tally(&p1, &CpuNtt, &sk1, 5, &mut rng);
        let ct2 = encrypt_tally(&p2, &CpuNtt, &sk2, 6, &mut rng);
        let job = ComputeJob {
            job_id: "gavel-tally-3".into(),
            operation: Operation::Add,
            input_commitments: vec![ciphertext_commitment(&ct1), ciphertext_commitment(&ct2)],
        };
        let err = execute_job(&job, &[ct1, ct2], "u6-test", "cpu-reference-ntt")
            .expect_err("mixed parameter sets must be refused, not panicked on");
        assert!(matches!(err, BridgeError::ParamsMismatch { .. }));

        let empty = ComputeJob {
            job_id: "gavel-tally-4".into(),
            operation: Operation::Add,
            input_commitments: vec![],
        };
        assert!(matches!(
            execute_job(&empty, &[], "u6-test", "cpu-reference-ntt"),
            Err(BridgeError::InputCountMismatch { .. })
        ));
    }

    #[test]
    fn scalar_mul_job_scales_the_tally() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(24);
        let sk = keygen(&params, &mut rng);
        let ct = encrypt_tally(&params, &CpuNtt, &sk, 7, &mut rng);
        let job = ComputeJob {
            job_id: "gavel-tally-5".into(),
            operation: Operation::ScalarMul(3),
            input_commitments: vec![ciphertext_commitment(&ct)],
        };
        let (output, settle) = execute_job(&job, &[ct], "u6-test", "cpu-reference-ntt")
            .expect("single-input scalar mul must execute");
        assert_eq!(settle.output_commitment, ciphertext_commitment(&output));
        assert_eq!(decrypt_tally(&params, &CpuNtt, &sk, &output), 21);
    }

    #[test]
    fn worker_rejects_mixed_ring_degrees_without_panicking() {
        // SOL-UMBRA-01: same parameter set, different ring degrees.
        // Before the remediation this job passed the commitment and
        // set checks (the set id did not cover N) and panicked inside
        // the core layer's polynomial addition. It must now be refused
        // as an error.
        let p_small = RlweParams::new(1024);
        let p_large = RlweParams::new(2048);
        let mut rng = Rng::from_seed(31);
        let sk_small = keygen(&p_small, &mut rng);
        let sk_large = keygen(&p_large, &mut rng);
        let ct_small = encrypt_tally(&p_small, &CpuNtt, &sk_small, 5, &mut rng);
        let ct_large = encrypt_tally(&p_large, &CpuNtt, &sk_large, 6, &mut rng);
        let job = ComputeJob {
            job_id: "gavel-tally-mixed-degree".into(),
            operation: Operation::Add,
            input_commitments: vec![
                ciphertext_commitment(&ct_small),
                ciphertext_commitment(&ct_large),
            ],
        };
        let err = execute_job(&job, &[ct_small, ct_large], "u6-test", "cpu-reference-ntt")
            .expect_err("mixed ring degrees must be refused, not panicked on");
        assert_eq!(
            err,
            BridgeError::RingDegreeMismatch {
                first: 1024,
                other: 2048
            }
        );
    }

    #[test]
    fn worker_rejects_forged_identity_with_wrong_degree() {
        // SOL-UMBRA-01, adversarial case: a hand-built ciphertext at
        // N=2048 stamped with the N=1024 parameter identity. Its
        // commitment is honestly computed over its own bytes, so the
        // commitment and identity checks both pass — only the explicit
        // ring-degree check stands between this job and a panic in the
        // core layer. It must fire.
        use umbra_core::{Poly, RlweCiphertext};
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(32);
        let sk = keygen(&params, &mut rng);
        let honest = encrypt_tally(&params, &CpuNtt, &sk, 5, &mut rng);
        let zero_2048 = Poly::new(vec![0u64; 2048], params.q());
        let forged = RlweCiphertext::new(zero_2048.clone(), zero_2048, params.identity());
        let job = ComputeJob {
            job_id: "gavel-tally-forged".into(),
            operation: Operation::Add,
            input_commitments: vec![
                ciphertext_commitment(&honest),
                ciphertext_commitment(&forged),
            ],
        };
        let err = execute_job(&job, &[honest, forged], "u6-test", "cpu-reference-ntt")
            .expect_err("a forged mixed-degree job must be refused, not panicked on");
        assert!(matches!(err, BridgeError::RingDegreeMismatch { .. }));
    }

    #[test]
    fn worker_rejects_forged_modulus_without_panicking() {
        // SOL-UMBRA-01 (REVERIFY-3): a hand-built ciphertext at the
        // right degree, stamped with the right parameter identity,
        // but whose polynomials live over a FOREIGN modulus. Its
        // commitment is honestly computed over its own bytes, so the
        // commitment, degree and identity checks all pass — only the
        // explicit modulus check stands between this job and a panic
        // inside `Poly::add`. It must return the typed error.
        use umbra_core::{Poly, RlweCiphertext};
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(34);
        let sk = keygen(&params, &mut rng);
        let honest = encrypt_tally(&params, &CpuNtt, &sk, 5, &mut rng);
        let foreign_q = params.q() + 2;
        let zero_foreign = Poly::new(vec![0u64; 1024], foreign_q);
        let forged = RlweCiphertext::new(zero_foreign.clone(), zero_foreign, params.identity());
        let job = ComputeJob {
            job_id: "gavel-tally-forged-modulus".into(),
            operation: Operation::Add,
            input_commitments: vec![
                ciphertext_commitment(&honest),
                ciphertext_commitment(&forged),
            ],
        };
        let err = execute_job(&job, &[honest, forged], "u6-test", "cpu-reference-ntt")
            .expect_err("a forged-modulus job must be refused, not panicked on");
        assert_eq!(
            err,
            BridgeError::ModulusMismatch {
                first: params.q(),
                other: foreign_q
            }
        );
    }

    #[test]
    fn tally_flow_runs_under_the_v2_parameter_set() {
        // Parameter swapping across the bridge path (SOL-UMBRA-01):
        // the same commit -> compute -> settle tally, executed under
        // the v2 set instead of v1, decrypts to the exact sum.
        use umbra_core::ParamSet;
        let params = RlweParams::with_set(1024, ParamSet::v2());
        let mut rng = Rng::from_seed(33);
        let sk = keygen(&params, &mut rng);
        let contributions = [10u64, 20, 12];
        let cts: Vec<_> = contributions
            .iter()
            .map(|&v| encrypt_tally(&params, &CpuNtt, &sk, v, &mut rng))
            .collect();
        let job = ComputeJob {
            job_id: "gavel-tally-v2".into(),
            operation: Operation::Add,
            input_commitments: cts.iter().map(ciphertext_commitment).collect(),
        };
        let (output, settle) = execute_job(&job, &cts, "u6-test", "cpu-reference-ntt")
            .expect("verified v2 inputs must execute");
        assert_eq!(settle.output_commitment, ciphertext_commitment(&output));
        assert_eq!(decrypt_tally(&params, &CpuNtt, &sk, &output), 42);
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
