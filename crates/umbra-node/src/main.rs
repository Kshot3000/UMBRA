//! UMBRA worker demo (Phase 1).
//!
//! This binary is a *local demo*, not a daemon: no sockets, no chain
//! connection, no job queue. It runs the exact flow Phase 4 will wire to
//! Midnight — commit, compute, settle — in-process:
//!
//! 1. Two "bidders" encrypt 8-bit values bit-by-bit (the toy encoding of
//!    this reference build: one bit per ring coefficient).
//! 2. The worker adds the ciphertexts homomorphically. In the (Z/2)^N
//!    plaintext space of this encoding that is a bitwise XOR, which the
//!    output verifies explicitly — the demo does not pretend it computed
//!    an integer sum of bids. (A real auction tally needs an integer
//!    encoding / TFHE-style PBS; see docs/ARCHITECTURE_CRITIQUE.md and
//!    the Phase 4 note in docs/ROADMAP.md.)
//! 3. The result is decrypted, checked, and its noise printed next to the
//!    decoding budget so the noise story is visible, not asserted.
//!
//! Fixed seed: the demo is reproducible on purpose.

use umbra_core::{
    ct_add, decrypt, encrypt, extract_lwe_sample, keygen, lwe_add, lwe_decrypt, lwe_encrypt,
    lwe_keygen, noise_estimate, CpuNtt, LweParams, RlweParams, Rng,
};
use umbra_cuda::select_backend;
use umbra_midnight::{ciphertext_commitment, CommitRequest, ComputeJob, Operation};

fn bits_of(byte: u8) -> Vec<u8> {
    (0..8).map(|i| (byte >> i) & 1).collect()
}

fn byte_of(bits: &[u8]) -> u8 {
    bits.iter()
        .enumerate()
        .fold(0u8, |acc, (i, &b)| acc | ((b & 1) << i))
}

fn main() {
    let params = RlweParams::new(1024);
    let backend = CpuNtt;
    println!("UMBRA Phase 1 demo — CPU reference only, no GPU, no security claim");
    println!(
        "params: N={}, q={}, sigma={}, delta={}, backend={}, selected={:?} (umbra-cuda backend is feature-gated; see select_backend)",
        params.n(),
        params.q(),
        params.sigma(),
        params.q() / 2,
        backend_name(&backend),
        select_backend()
    );

    let mut rng = Rng::from_seed(0x554D_4252_4100_0001); // "UMBRA\0\0\x01"
    let sk = keygen(&params, &mut rng);

    // Two toy bids, as in the Silent Gavel live Preview run (76 and 92).
    let bid_a = 76u8;
    let bid_b = 92u8;
    let bits_a = bits_of(bid_a);
    let bits_b = bits_of(bid_b);

    let ct_a = encrypt(&params, &backend, &sk, &bits_a, &mut rng);
    let ct_b = encrypt(&params, &backend, &sk, &bits_b, &mut rng);

    // Commit (hash-only, placeholder commitment — see umbra-midnight docs).
    let commit = CommitRequest {
        job_id: "demo-silent-gavel-xor".to_string(),
        ciphertext_commitment: ciphertext_commitment(&ct_a),
        ring_degree: params.n(),
        params_id: ct_a.params_id(),
    };
    println!(
        "commit: job={} ring_degree={} ct_a commitment={:#018x}",
        commit.job_id, commit.ring_degree, commit.ciphertext_commitment
    );

    // Compute (off-chain worker step).
    let job = ComputeJob {
        job_id: commit.job_id.clone(),
        operation: Operation::Add,
        input_commitments: vec![ciphertext_commitment(&ct_a), ciphertext_commitment(&ct_b)],
    };
    let ct_sum = ct_add(&ct_a, &ct_b);
    let settle = job.settle_for(
        &ct_sum,
        format!("worker demo, backend {}", backend_name(&backend)),
    );
    println!(
        "settle: job={} output commitment={:#018x} attestation={:?}",
        settle.job_id, settle.output_commitment, settle.attestation
    );

    // Decrypt + verify against the expected XOR.
    let out_bits = decrypt(&params, &backend, &sk, &ct_sum);
    let got = byte_of(&out_bits[..8]);
    let expected = bid_a ^ bid_b;
    let noise_fresh = noise_estimate(&params, &backend, &sk, &ct_a, &bits_a);
    let xor_bits: Vec<u8> = bits_a.iter().zip(&bits_b).map(|(a, b)| a ^ b).collect();
    let noise_sum = noise_estimate(&params, &backend, &sk, &ct_sum, &xor_bits);
    println!("bids: {bid_a} XOR {bid_b} -> decrypted {got} (expected {expected})");
    println!(
        "noise: fresh max|e|={noise_fresh}, after add max|e|={noise_sum}, decoding budget delta/2={}",
        params.q() / 4
    );
    assert_eq!(got, expected, "demo verification failed");
    println!("demo OK: roundtrip verified, noise well under budget");

    // LWE layer: single-bit ciphertexts (bit 4 of the bids: 0 vs 1), and
    // RLWE -> LWE sample extraction of the sum's constant bit (bit 0 of
    // the XOR result, which is 0 for these bids).
    let lwe_params = LweParams::default();
    let lwe_sk = lwe_keygen(&lwe_params, &mut rng);
    let bit_sum = lwe_add(
        &lwe_params,
        &lwe_encrypt(&lwe_params, &lwe_sk, bits_a[4], &mut rng),
        &lwe_encrypt(&lwe_params, &lwe_sk, bits_b[4], &mut rng),
    );
    let lwe_bit = lwe_decrypt(&lwe_params, &lwe_sk, &bit_sum);
    let (ext_params, ext_sk, ext_ct) = extract_lwe_sample(&params, &sk, &ct_sum);
    let ext_bit = lwe_decrypt(&ext_params, &ext_sk, &ext_ct);
    println!(
        "lwe: n={} bit4 {} XOR {} -> decrypted {} (expected {}) ; extracted RLWE constant bit -> {} (expected {})",
        lwe_params.n(),
        bits_a[4],
        bits_b[4],
        lwe_bit,
        bits_a[4] ^ bits_b[4],
        ext_bit,
        expected & 1
    );
    assert_eq!(
        lwe_bit,
        bits_a[4] ^ bits_b[4],
        "LWE demo verification failed"
    );
    assert_eq!(ext_bit, expected & 1, "extraction demo verification failed");
    println!("demo OK: LWE roundtrip + sample extraction verified");
}

fn backend_name(b: &CpuNtt) -> &'static str {
    use umbra_core::NttBackend;
    b.name()
}
