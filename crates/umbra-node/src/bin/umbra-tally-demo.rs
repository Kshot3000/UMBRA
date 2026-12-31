//! UMBRA Phase 4 demo — Silent Gavel addition-only tally (U6).
//!
//! Runs the bridge prototype end to end, in-process (no chain, no
//! sockets): five synthetic bid-amount contributions are encrypted
//! under the tally encoding, committed hash-only, added by the worker
//! under encryption, settled with an attestation, and only the total
//! is decrypted.
//!
//! SCOPE LIMIT, in plain words: this tallies. It does not select a
//! winner, compare bids, or enforce a reserve — those need the U4 PBS
//! path and are future work. The commitment is a SHA-256 digest of the
//! ciphertext bytes and the attestation is an attestation; neither is
//! a proof.
//!
//! Fixed seed: the demo is reproducible on purpose.

use umbra_core::{keygen, CpuNtt, NttBackend, RlweParams, Rng};
use umbra_midnight::{
    commit_for, decrypt_tally, execute_job, encrypt_tally, tally_max_total, ComputeJob, Operation,
};

fn main() {
    let params = RlweParams::new(1024);
    let backend = CpuNtt;
    println!("UMBRA Phase 4 demo — Silent Gavel addition-only tally (off-chain prototype)");
    println!(
        "params: N={}, q={}, sigma={}, params_id={:#018x}, backend={}",
        params.n,
        params.q,
        params.sigma,
        params.set_id(),
        backend.name()
    );
    println!(
        "tally encoding: scale=q/4096, totals unambiguous up to {}",
        tally_max_total(&params)
    );

    let mut rng = Rng::from_seed(0x554D_4252_4100_0006); // "UMBRA\0\0\x06"
    let sk = keygen(&params, &mut rng);

    // Synthetic contributions (generated here; no real bids exist in
    // this demo). Five bid amounts, tallied under encryption.
    let contributions: [u64; 5] = [76, 92, 41, 130, 58];
    let expected: u64 = contributions.iter().sum();
    let cts: Vec<_> = contributions
        .iter()
        .map(|&v| encrypt_tally(&params, &backend, &sk, v, &mut rng))
        .collect();

    // Commit: hash-only commitments, one per contribution.
    let job_id = "demo-silent-gavel-tally";
    for (i, ct) in cts.iter().enumerate() {
        let commit = commit_for(job_id, ct);
        println!(
            "commit[{i}]: job={} ring_degree={} params_id={:#018x} commitment={}",
            commit.job_id, commit.ring_degree, commit.params_id, commit.ciphertext_commitment
        );
    }

    // Compute: the worker verifies every commitment, then adds under
    // encryption. It never sees a plaintext contribution.
    let job = ComputeJob {
        job_id: job_id.to_string(),
        operation: Operation::Add,
        input_commitments: cts.iter().map(umbra_midnight::ciphertext_commitment).collect(),
    };
    let (output, settle) = execute_job(&job, &cts, "tally-demo", backend.name())
        .expect("worker refused a job whose commitments verify");

    // Settle: output commitment + attestation only.
    println!(
        "settle: job={} output commitment={}",
        settle.job_id, settle.output_commitment
    );
    println!("attestation: {}", settle.attestation);
    assert_eq!(
        settle.output_commitment,
        umbra_midnight::ciphertext_commitment(&output),
        "settled commitment must recompute from the output ciphertext"
    );

    // Only the total is decrypted.
    let total = decrypt_tally(&params, &backend, &sk, &output);
    println!(
        "tally: {} contributions -> decrypted total {total} (expected {expected})",
        contributions.len()
    );
    assert_eq!(total, expected, "tally verification failed");
    println!(
        "scope: addition-only tally — no winner selection, no bid comparison, no reserve enforcement"
    );
    println!("demo OK: commit -> compute -> settle verified end to end");
}
