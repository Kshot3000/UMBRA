//! UMBRA Phase 4 live driver — Silent Gavel addition-only tally,
//! Preview deployment edition (U6 live run).
//!
//! Runs the exact off-chain half of the U6 demo (same fixed seed, same
//! five contributions, same bridge calls) and emits a JSON manifest
//! for the on-chain runner (`contracts/live-preview/run.mjs`):
//!
//! - one entry per contribution: the SHA-256 digest of the serialised
//!   ciphertext bytes. Since the bridge moved off its 64-bit placeholder
//!   hash, this one digest is both the bridge commitment the worker
//!   re-verifies and the `Bytes<32>` the contract stores on-chain.
//! - the settle entry: output ciphertext's SHA-256 digest and the
//!   SHA-256 of the worker attestation string.
//! - the on-chain job key: SHA-256 of the job label string (the
//!   contract keys jobs by Bytes<32>; the bridge job id is the label),
//!   and the job's input cap, which the v2 contract fixes at openJob.
//!
//! The worker path is the bridge's own: `commit_for` for every input,
//! `execute_job` re-verifies every commitment before adding, and the
//! settled output must decrypt to the exact expected total before the
//! manifest is written — a manifest is only emitted for a verified
//! off-chain run.

use umbra_core::{keygen, CpuNtt, NttBackend, RlweParams, Rng};
use umbra_midnight::{
    ciphertext_bytes, ciphertext_commitment, commit_for, decrypt_tally, execute_job,
    encrypt_tally, tally_max_total, Commitment, ComputeJob, Operation,
};

fn main() {
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tally-manifest.json".to_string());

    let params = RlweParams::new(1024);
    let backend = CpuNtt;
    let mut rng = Rng::from_seed(0x554D_4252_4100_0006); // "UMBRA\0\0\x06" — same seed as the U6 demo
    let sk = keygen(&params, &mut rng);

    // Same five synthetic contributions as the U6 demo.
    let contributions: [u64; 5] = [76, 92, 41, 130, 58];
    let expected: u64 = contributions.iter().sum();
    assert_eq!(expected, 397, "the U6 scenario total is 397 by construction");
    assert!(expected <= tally_max_total(&params));

    let cts: Vec<_> = contributions
        .iter()
        .map(|&v| encrypt_tally(&params, &backend, &sk, v, &mut rng))
        .collect();

    let job_label = "umbra-live-preview-tally-1";
    let commits: Vec<_> = cts.iter().map(|ct| commit_for(job_label, ct)).collect();
    for c in &commits {
        assert_eq!(c.ring_degree, 1024);
        assert_eq!(c.params_id, params.set_id());
    }

    // Worker: verify every commitment, then add under encryption.
    let job = ComputeJob {
        job_id: job_label.to_string(),
        operation: Operation::Add,
        input_commitments: commits.iter().map(|c| c.ciphertext_commitment).collect(),
    };
    let (output, settle) =
        execute_job(&job, &cts, "umbra-preview-worker", backend.name())
            .expect("worker refused a job whose commitments verify");
    assert_eq!(
        settle.output_commitment,
        ciphertext_commitment(&output),
        "settled commitment must recompute from the output ciphertext"
    );

    // Only the total is decrypted — and it must be exact before any
    // manifest leaves this process.
    let total = decrypt_tally(&params, &backend, &sk, &output);
    assert_eq!(total, expected, "tally verification failed");

    let commit_entries: Vec<String> = cts
        .iter()
        .zip(commits.iter())
        .enumerate()
        .map(|(i, (ct, c))| {
            let bytes = ciphertext_bytes(ct);
            // The bridge commitment IS the on-chain digest.
            assert_eq!(c.ciphertext_commitment, Commitment::sha256(&bytes));
            format!(
                "    {{\"index\": {i}, \"value\": {}, \"ciphertextBytesLen\": {}, \
                 \"ciphertextBytesSha256\": \"{}\"}}",
                contributions[i],
                bytes.len(),
                c.ciphertext_commitment
            )
        })
        .collect();
    let out_bytes = ciphertext_bytes(&output);
    let manifest = format!(
        "{{\n  \"jobLabel\": \"{job_label}\",\n  \"jobIdSha256\": \"{}\",\n  \
         \"paramsId\": {},\n  \"paramsIdHex\": \"{:#018x}\",\n  \"ringDegree\": 1024,\n  \
         \"inputCap\": {},\n  \
         \"contributions\": [76, 92, 41, 130, 58],\n  \"expectedTotal\": {expected},\n  \
         \"decryptedTotal\": {total},\n  \"commits\": [\n{}\n  ],\n  \
         \"output\": {{\"ciphertextBytesLen\": {}, \"ciphertextBytesSha256\": \"{}\"}},\n  \
         \"attestation\": \"{}\",\n  \"attestationSha256\": \"{}\"\n}}\n",
        Commitment::sha256(job_label.as_bytes()),
        params.set_id(),
        params.set_id(),
        contributions.len(),
        commit_entries.join(",\n"),
        out_bytes.len(),
        settle.output_commitment,
        settle.attestation.replace('\\', "\\\\").replace('"', "\\\""),
        Commitment::sha256(settle.attestation.as_bytes()),
    );
    std::fs::write(&out_path, &manifest).expect("write manifest");
    println!("job: {job_label}");
    for (i, c) in commits.iter().enumerate() {
        println!("commit[{i}]: on-chain digest={}", c.ciphertext_commitment);
    }
    println!("attestation: {}", settle.attestation);
    println!("tally: 5 contributions -> decrypted total {total} (expected {expected})");
    println!("manifest written to {out_path}");
}
