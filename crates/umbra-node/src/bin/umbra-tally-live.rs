//! UMBRA Phase 4 live driver — Silent Gavel addition-only tally,
//! Preview deployment edition (U6 live run).
//!
//! Runs the exact off-chain half of the U6 demo (same fixed seed, same
//! five contributions, same bridge calls) and emits a JSON manifest
//! for the on-chain runner (`contracts/live-preview/run.mjs`):
//!
//! - one entry per contribution: the bridge placeholder commitment
//!   (u64, SipHash — wiring only) AND the SHA-256 digest of the
//!   serialised ciphertext bytes, which is the digest actually posted
//!   on-chain. The U6 evidence names SHA-256 over `ciphertext_bytes`
//!   as the real hash a deployment must fix on; this run fixes it.
//! - the settle entry: output ciphertext's SHA-256 digest and the
//!   SHA-256 of the worker attestation string.
//! - the on-chain job key: SHA-256 of the job label string (the
//!   contract keys jobs by Bytes<32>; the bridge job id is the label).
//!
//! The worker path is the bridge's own: `commit_for` for every input,
//! `execute_job` re-verifies every commitment before adding, and the
//! settled output must decrypt to the exact expected total before the
//! manifest is written — a manifest is only emitted for a verified
//! off-chain run.

use sha2::{Digest, Sha256};
use umbra_core::{keygen, CpuNtt, NttBackend, RlweParams, Rng};
use umbra_midnight::{
    ciphertext_bytes, commit_for, decrypt_tally, execute_job, encrypt_tally, tally_max_total,
    ComputeJob, Operation,
};

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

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
        // Ciphertexts are stamped with the full parameter identity
        // (SOL-UMBRA-01), not the set-level id: `commit_for` carries
        // the stamp, so it must compare against `identity()`.
        assert_eq!(c.params_id, params.identity());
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
        umbra_midnight::ciphertext_commitment(&output),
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
            format!(
                "    {{\"index\": {i}, \"value\": {}, \"bridgeCommitment\": \"{:#018x}\", \
                 \"ciphertextBytesLen\": {}, \"ciphertextBytesSha256\": \"{}\"}}",
                contributions[i],
                c.ciphertext_commitment,
                bytes.len(),
                sha256_hex(&bytes)
            )
        })
        .collect();
    let out_bytes = ciphertext_bytes(&output);
    let manifest = format!(
        "{{\n  \"jobLabel\": \"{job_label}\",\n  \"jobIdSha256\": \"{}\",\n  \
         \"paramsId\": {},\n  \"paramsIdHex\": \"{:#018x}\",\n  \"ringDegree\": 1024,\n  \
         \"contributions\": [76, 92, 41, 130, 58],\n  \"expectedTotal\": {expected},\n  \
         \"decryptedTotal\": {total},\n  \"commits\": [\n{}\n  ],\n  \
         \"output\": {{\"bridgeCommitment\": \"{:#018x}\", \"ciphertextBytesLen\": {}, \
         \"ciphertextBytesSha256\": \"{}\"}},\n  \"attestation\": \"{}\",\n  \
         \"attestationSha256\": \"{}\"\n}}\n",
        sha256_hex(job_label.as_bytes()),
        // The manifest's paramsId is the identity the ciphertexts are
        // stamped with (SOL-UMBRA-01) — the same value the worker
        // attestation carries — not the set-level id.
        params.identity(),
        params.identity(),
        commit_entries.join(",\n"),
        settle.output_commitment,
        out_bytes.len(),
        sha256_hex(&out_bytes),
        settle.attestation.replace('\\', "\\\\").replace('"', "\\\""),
        sha256_hex(settle.attestation.as_bytes()),
    );
    std::fs::write(&out_path, &manifest).expect("write manifest");
    println!("job: {job_label}");
    for (i, c) in commits.iter().enumerate() {
        println!(
            "commit[{i}]: bridge commitment={:#018x} on-chain digest={}",
            c.ciphertext_commitment,
            sha256_hex(&ciphertext_bytes(&cts[i]))
        );
    }
    println!("attestation: {}", settle.attestation);
    println!("tally: 5 contributions -> decrypted total {total} (expected {expected})");
    println!("manifest written to {out_path}");
}
