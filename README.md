# UMBRA

**Unified Modular Bootstrapping & Ring-Lattice Acceleration**

**Project website:** [static site source](docs/index.html) · [local preview, GitHub Pages setup, and evidence policy](docs/WEBSITE.md).

An open-source, CUDA-accelerated Fully Homomorphic Encryption (FHE)
coprocessor for Cardano's **Midnight** privacy blockchain.

Midnight's Compact contracts and zero-knowledge proofs handle private
individual state, identity, and selective disclosure. UMBRA extends
that with **shared encrypted state** — GPU nodes computing over
multi-party encrypted data (sealed-bid auctions, private order books,
confidential inference) without ever decrypting it, replacing
trusted-hardware assumptions (TEEs) with lattice-based mathematics.

## Borrow a GPU, keep your secret

Midnight advises against proving on someone else's machine, because that
machine reads what is being proved. **[umbra.kshot.tech/veil](https://umbra.kshot.tech/veil/)**
makes a real Midnight proof with two helpers that only ever see random
numbers, and lets you turn them against you. The prover is Midnight's released
one, unmodified. A helper can be an ordinary gaming card.
[How it works, what it saves and what it does not protect](docs/VEIL.md).

## Try to cheat it

An operator who cannot read your bids can still lie about who won.
**[umbra.kshot.tech/court](https://umbra.kshot.tech/court/)** lets you be that
operator: it runs an auction on encrypted bids in your browser, you change the
result or a single one of 460,949,944 numbers, and the dispute finds it. The
other side of that dispute is a Cardano contract.
[How it works, what it costs and what it does not prove](docs/COURT.md).

## Status — finished prototype (Phases 1–4)

Every figure below is measured, and each row names the evidence doc
that records the run. Derived estimates are labelled estimates and
never presented as measurements.

| Claim | Status |
|---|---|
| RLWE encrypt/decrypt, homomorphic add & scalar mul | ✅ Implemented, tested (`umbra-core`) |
| LWE single-bit encrypt/decrypt, add & scalar mul, RLWE→LWE sample extraction | ✅ Implemented, tested (`umbra-core::lwe`) |
| LWE key switching, RGSW external product, CMUX, blind-rotation PBS (CPU prototype) | ✅ Implemented, tested — identity and NOT lookups end to end ([U4](docs/evidence/u4.md)) |
| Forward/inverse NTT, negacyclic ring multiplication; fused GPU NTT kernel | ✅ CPU reference tested against the naive O(N²) product; fused CUDA kernel bit-for-bit gated ([U3](docs/evidence/u3.md)) |
| GPU external product | ✅ Measured on an RTX 3090: batched E=512 at 154.14 µs/EP, 6,488 EP/s, bit-for-bit gated ([U4](docs/evidence/u4.md)) |
| Resident external-product API + end-to-end GPU bootstrap | ✅ Measured: resident EP 288.6 µs/EP; end-to-end GPU PBS **328.2 ms/PBS** (~4.3× the CPU prototype's ~1.40 s), replacing the earlier ~158 ms derived estimate, which is retired ([U4R](docs/evidence/u4.md)) |
| Versioned parameter sets (v1/v2) + RNS limbs with CRT recombination | ✅ Implemented, gated at every N ([U5](docs/evidence/u5.md)) |
| Lattice-estimator runs, classical **and** quantum cost models | ✅ Recorded for v1/v2/two-limb sets ([U5](docs/evidence/u5.md)). Both single-limb sets stay **teaching sets**; the two-limb configuration clears a 128-bit target under both models **only at N=4096** |
| Midnight Compact bridge prototype + Silent Gavel tally demo | ✅ Commit → compute → settle worker flow and an addition-only encrypted tally (5 contributions → 397, exact) run end to end; the hash-only Compact job-board contract compiles with `compact 0.5.3` — **compiled, not deployed** ([U6](docs/evidence/u6.md)) |
| Standalone TFHE-rs GPU benchmark (Silent Gavel load test) | ✅ Ran on an RTX 3090 in WSL2; PBS 2.16× GPU over CPU ([HERMES-U2](docs/evidence/hermes-u2.md), [U2B](docs/evidence/hermes-u2.md)) |
| Proving a worker wrong on Cardano ([UMBRA Court](docs/COURT.md)) | ✅ An encrypted auction with winner selection, every number of which can be disputed. A dispute ends with a contract checking one number: at most 9,343 bytes and 26% of a transaction's memory, in an emulator. **Not deployed, not reviewed** ([evidence](docs/evidence/court.md)) |
| Private help with Midnight proofs ([UMBRA Veil](docs/VEIL.md)) | ✅ Two untrusted helpers, or one, do the heaviest steps of a proof by `midnight-proofs` 0.8.3, and Midnight's verifier accepts it. With two RTX 3090s behind a simulated 50 Mbit/s home connection, a WebAssembly prover goes from 10.4 to 5.7 s, start to finish. The cards give the CPU's exact answers. **Not reviewed; native provers get slower with help, not faster** ([evidence](docs/evidence/veil.md)) |
| Threshold decryption, distributed keys | ❌ Design discussion only (critique §4) — not implemented |
| Production samplers (CSPRNG + CDT/Knuth–Yao) | ❌ Not implemented — the Phase 1 deterministic PRNG and sampler remain; see Limits |
| Security | ⚠️ **No production security claim.** Teaching parameter sets, a deterministic non-cryptographic PRNG, and a non-constant-time sampler. Do not protect real data with this. |

The phase-gate review for this finished-prototype state, assessed
commitment-by-commitment against `docs/LATTICE_THREAT_MODEL.md`, is
[`docs/evidence/product-completion.md`](docs/evidence/product-completion.md).

## Limits (stated plainly)

- **Teaching parameters only.** No parameter set in this repo is a
  production set. The estimator runs say exactly which configurations
  clear which target, and the demo runs a teaching set (v1, N=1024)
  and claims no security level for it.
- **The bridge commitment is a placeholder hash** (64-bit) and the
  settlement attestation is an attestation, **not a proof** of correct
  evaluation. The Compact contract stores caller-supplied 32-byte
  digests; a production deployment must fix one real ≥256-bit hash
  (e.g. SHA-256 over the ciphertext bytes) on both sides.
- **The tally only adds.** Winner selection, bid comparison and
  reserve enforcement are not implemented; they need the PBS path
  composed into the bridge, which is future work.
- **No threshold decryption, no key rotation / re-encryption path, no
  worker payment or anti-spam economics yet** — these are design
  problems recorded in the roadmap and the critique, not solved
  silently.
- The end-to-end GPU bootstrap still performs sample extraction and
  LWE key switching on the CPU reference (deterministic exact
  arithmetic); no GPU number is claimed for those steps, and none is
  claimed for the tally, whose addition has no NTT work to accelerate.

## Quick start

```sh
cargo test --workspace          # full test suite
cargo run -p umbra-node         # demo: encrypt two toy bids (76, 92),
                                # compute bitwise XOR, decrypt, print noise
cargo run -p umbra-node --bin umbra-tally-demo
                                # Phase 4 demo: Silent Gavel
                                # addition-only tally, commit -> compute
                                # -> settle, end to end
```

GPU paths build with `--features umbra-cuda/cuda` and need a CUDA
toolchain; the core workspace builds offline with a stock Rust
toolchain. The standalone
[Silent Gavel GPU benchmark](backends/tfhe-rs/README.md#silent-gavel-gpu-load-test)
uses TFHE-rs to evaluate encrypted auctions. It sweeps concurrent jobs on one
GPU and records checked auctions per second, service latency, and GPU telemetry.

## Layout

```
crates/
  umbra-core/      Math: modarith, NTT, RLWE, LWE, key switching, PBS,
                   RNS limbs, versioned parameter sets, samplers, traits
  umbra-cuda/      CUDA backend: fused NTT, batched + resident external
                   product, GPU blind rotation / PBS path
  umbra-court/     Encrypted computation with one-step fraud proofs
  umbra-court-web/ The same for the page at docs/court
  umbra-eval/      Backend evaluation harness
  umbra-node/      Worker demo binaries (local demos, not yet a daemon)
  umbra-midnight/  Commit / Compute / Settle bridge (hash-only,
                   placeholder commitment — not a ZK proof)
veil/              Private help with Midnight proofs (its own workspace)
contracts/
  cardano/             The contract that settles a dispute (Aiken)
  umbra-tally.compact  Hash-only Compact job board (compiles; not deployed)
docs/
  ARCHITECTURE_CRITIQUE.md   Bottlenecks, RNS, threshold security,
                             verifiable execution, Midnight gaps
  COURT.md                   Proving a worker wrong on Cardano
  VEIL.md                    Untrusted GPUs helping with Midnight proofs
  ROADMAP.md                 The 4 phases
  HERMES_BRIEF.md            Historical Phase 2 hardware-seat brief
  LATTICE_THREAT_MODEL.md    Binding security commitments + review log
  evidence/                  Measured evidence for every claim above
```

Parameters: ring R_q = Z_q[X]/(X^N + 1), N ∈ {1024, 2048, 4096}.
Versioned sets: **v1** q = 998244353 and **v2** q2 = 897581057 (each a
~30-bit NTT prime, one RNS limb; the two-limb product Q ≈ 2^59.64) —
see `crates/umbra-core/src/params.rs` and
[`docs/evidence/u5.md`](docs/evidence/u5.md). Ternary secret, Gaussian
error σ = 3.2, binary messages encoded at delta = q/2.

## Team / roadmap

- **Phase 1 (CPU reference)** — done, verified in this repo.
- **Phase 2 (CUDA kernels & benchmarking)** — done: TFHE-rs evaluation
  harness, fused NTT, batched/resident external product, measured
  end-to-end GPU bootstrap (evidence: U2/U2B/U3/U4/U4R).
- **Phase 3 (crypto-agile abstraction)** — done except production
  samplers: versioned parameter sets, RNS limbs, and estimator runs
  under classical and quantum cost models (evidence: U5).
- **Phase 4 (Midnight Compact bridge)** — prototype done: bridge
  worker flow, addition-only Silent Gavel tally demo, compiled
  hash-only Compact job board (evidence: U6). Deployment, winner
  selection via PBS, and threshold decryption are future work, not
  claims.

Full detail in [`docs/ROADMAP.md`](docs/ROADMAP.md) and the critique
in [`docs/ARCHITECTURE_CRITIQUE.md`](docs/ARCHITECTURE_CRITIQUE.md) —
which is also where the hard problems (PBS cost, threshold smudging
noise, why a "ZK proof of FHE evaluation" is *not* the v1 plan) are
written down instead of hand-waved.

## License

MIT — see `LICENSE`.
