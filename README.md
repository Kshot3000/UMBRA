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
| Midnight Compact bridge prototype + Silent Gavel tally demo | ✅ Commit → compute → settle worker flow and an addition-only encrypted tally (5 contributions → 397, exact) run end to end ([U6](docs/evidence/u6.md)) |
| Midnight Preview deployment | ✅ The v1 hash-only job board was **deployed to Midnight Preview (testnet)**, all five commits and the settlement landed, and the ledger was verified through the Preview indexer ([U6 live](docs/evidence/u6-preview.md)) |
| Compact job board v2: roles + job lifecycle | ✅ Requester/worker keys derived in-circuit from a private witness, OPEN → CLOSED → SETTLED / CANCELLED lifecycle, input cap, input-set digest; compiled and simulator-tested in CI against Compact 0.36.1. **Not yet redeployed** — the Preview evidence is for v1 |
| Eligible, unlinkable contributors | ✅ Restricted jobs accept only contributors in a registrar-managed Merkle tree; `commitEligible` proves membership without revealing which leaf and posts a per-job nullifier (one commit per job, unlinkable across jobs). Simulator-tested in CI; not yet redeployed |
| SHA-256 ciphertext commitments | ✅ The bridge commitment is SHA-256 over the ciphertext bytes — the same `Bytes<32>` the contract stores; a test pins it to the digest recorded on Preview |
| Standalone TFHE-rs GPU benchmark (Silent Gavel load test) | ✅ Ran on an RTX 3090 in WSL2; PBS 2.16× GPU over CPU ([HERMES-U2](docs/evidence/hermes-u2.md), [U2B](docs/evidence/hermes-u2.md)) |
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
- **The settlement attestation is an attestation, not a proof** of
  correct evaluation. Commitments are SHA-256 over the ciphertext
  bytes on both sides, but the contract stores caller-supplied
  digests: it cannot check the hash, and it does not check what the
  worker computed — only that the assigned worker settled.
- **Eligibility has one trusted registrar.** Restricted jobs only
  accept contributors the deployer registered (proved in zero
  knowledge, one commit per contributor per job, unlinkable across
  jobs), but the registrar is a single party and contributors cannot
  yet be removed. Unrestricted jobs still accept any caller.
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

Compact contract (needs the [Compact toolchain](https://docs.midnight.network/getting-started/installation)
and Node 22+):

```sh
cd contracts
compact update 0.36.1           # pinned toolchain (language 0.28)
npm run compile:fast            # compile without proving keys
npm ci && npm test              # contract simulator tests, no chain
npm run compile                 # full compile with keys, before deploying
```

The Preview runner (`contracts/live-preview/run.mjs`) deploys the
contract, opens a job, posts the commits from
`cargo run -p umbra-node --bin umbra-tally-live`, settles as the
assigned worker and verifies the ledger through the Preview indexer.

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
  umbra-eval/      Backend evaluation harness
  umbra-node/      Worker demo binaries (local demos, not yet a daemon)
  umbra-midnight/  Commit / Compute / Settle bridge (SHA-256
                   ciphertext commitments — not a ZK proof)
contracts/
  umbra-tally.compact  Hash-only Compact job board v2 (roles, lifecycle,
                       eligible contributors)
  test/                Contract simulator tests (run in CI)
  live-preview/        Midnight Preview deploy + verify runner
docs/
  ARCHITECTURE_CRITIQUE.md   Bottlenecks, RNS, threshold security,
                             verifiable execution, Midnight gaps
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
- **Phase 4 (Midnight Compact bridge)** — prototype done and
  deployed to Preview: bridge worker flow, addition-only Silent Gavel
  tally demo, hash-only Compact job board (evidence: U6, U6 live), now
  with requester/worker roles and a job lifecycle (v2, CI-tested, not
  yet redeployed) and ZK contributor eligibility. Winner selection via
  PBS and threshold decryption are future work, not claims.

Full detail in [`docs/ROADMAP.md`](docs/ROADMAP.md) and the critique
in [`docs/ARCHITECTURE_CRITIQUE.md`](docs/ARCHITECTURE_CRITIQUE.md) —
which is also where the hard problems (PBS cost, threshold smudging
noise, why a "ZK proof of FHE evaluation" is *not* the v1 plan) are
written down instead of hand-waved.

## License

MIT — see `LICENSE`.
