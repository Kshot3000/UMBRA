# UMBRA

**Unified Modular Bootstrapping & Ring-Lattice Acceleration**

**Project website:** [static site source](docs/index.html) · [local preview, GitHub Pages setup, and evidence policy](docs/WEBSITE.md).

An open-source, CUDA-accelerated Fully Homomorphic Encryption (FHE)
coprocessor design for Cardano's **Midnight** privacy blockchain.

Midnight's Compact contracts and zero-knowledge proofs handle private
individual state, identity, and selective disclosure. UMBRA aims to
extend that with **shared encrypted state** — decentralised GPU nodes
computing over multi-party encrypted data (sealed-bid auctions,
private order books, confidential inference) without ever decrypting
it, replacing trusted-hardware assumptions (TEEs) with lattice-based
mathematics.

## Status — CPU reference and standalone GPU experiments

| Claim | Status |
|---|---|
| RLWE encrypt/decrypt, homomorphic add & scalar mul | ✅ Implemented, tested (`umbra-core`) |
| LWE single-bit encrypt/decrypt, add & scalar mul, RLWE→LWE sample extraction | ✅ Implemented, tested (`umbra-core::lwe`; workspace suite 26 passed) |
| LWE key switching | ❌ Not implemented — extraction only; switching key is the next LWE step (see roadmap) |
| Forward/inverse NTT, negacyclic ring multiplication | ✅ Implemented, tested against naive O(N²) reference |
| CUDA / GPU acceleration | TFHE-rs ran on an RTX 3090 in WSL2 ([HERMES-U2](docs/evidence/hermes-u2.md)). The in-tree `umbra-cuda` trait stub still delegates to the CPU. |
| Bootstrapping (PBS), ciphertext×ciphertext multiplication | Benchmarked in standalone TFHE-rs. The custom backend remains Phase 2+ work. |
| Threshold decryption, distributed keys | ❌ Design discussion only (critique §4) |
| Midnight Compact contract / on-chain integration | ❌ Types sketched in `umbra-midnight`; no contract yet — Phase 4 |
| Security | ⚠️ **No security claim.** Teaching/reference parameters, a deterministic non-cryptographic PRNG, and a non-constant-time sampler. Do not protect real data with this. |

## Quick start

```sh
cargo test --workspace          # full test suite
cargo run -p umbra-node         # demo: encrypt two toy bids (76, 92),
                                # compute bitwise XOR, decrypt, print noise
```

The core workspace builds offline with a stock Rust toolchain. The standalone
[Silent Gavel GPU benchmark](backends/tfhe-rs/README.md#silent-gavel-gpu-load-test)
uses TFHE-rs to evaluate encrypted auctions. It sweeps concurrent jobs on one
GPU and records checked auctions per second, service latency, and GPU telemetry.

## Layout

```
crates/
  umbra-core/      Phase 1 math: modarith, NTT, RLWE, LWE, samplers, traits
  umbra-cuda/      Backend seam for Phase 2 CUDA (stub — delegates to CPU)
  umbra-node/      Worker demo binary (local demo, not yet a daemon)
  umbra-midnight/  Commit / Compute / Settle bridge types (hash-only,
                   placeholder commitment — not a ZK proof)
docs/
  ARCHITECTURE_CRITIQUE.md   Bottlenecks, RNS, threshold security,
                             verifiable execution, Midnight gaps
  ROADMAP.md                 The 4 phases
  HERMES_BRIEF.md            Phase 2 hardware-seat task list
```

Parameters: ring R_q = Z_q[X]/(X^N + 1), N ∈ {1024, 2048, 4096},
q = 998244353 (a ~30-bit NTT prime, one RNS limb — see
`crates/umbra-core/src/params.rs` for the reasoning), ternary secret,
Gaussian error σ = 3.2, binary messages encoded at delta = q/2.

## Team / roadmap

- **Phase 1 (CPU reference)** — built and verified in this repo.
- **Phase 2 (CUDA kernels & benchmarking) — Hermes' lane.** Hermes is
  the hardware seat (RTX 3090 rig): she verifies Phase 1 on real
  hardware, builds the TFHE-rs / PhantomFHE / HEonGPU evaluation
  harness, and prototypes the fused NTT kernel. Her ready-to-start
  brief, with task ids HERMES-U1…U3 and the
  measured-numbers-only / same-machine-baseline rules, is in
  [`docs/HERMES_BRIEF.md`](docs/HERMES_BRIEF.md).
- **Phase 3** — crypto-agile abstraction hardened: RNS limbs,
  versioned parameter sets, production samplers.
- **Phase 4** — Midnight Compact bridge and an encrypted-tally demo
  based on **Silent Gavel**, the sealed-bid auction already live on
  Midnight Preview.

Full detail in [`docs/ROADMAP.md`](docs/ROADMAP.md) and the critique
in [`docs/ARCHITECTURE_CRITIQUE.md`](docs/ARCHITECTURE_CRITIQUE.md) —
which is also where the hard problems (PBS cost, threshold smudging
noise, why a "ZK proof of FHE evaluation" is *not* the v1 plan) are
written down instead of hand-waved.

## License

MIT — see `LICENSE`.
