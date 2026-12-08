# UMBRA Roadmap

UMBRA — *Unified Modular Bootstrapping & Ring-Lattice Acceleration* —
an open-source, CUDA-accelerated Fully Homomorphic Encryption (FHE)
coprocessor for Cardano's Midnight privacy blockchain. Midnight's
Compact contracts and ZK proofs handle private individual state,
identity, and selective disclosure; UMBRA's goal is to extend that with
**shared encrypted state**: computation over multi-party encrypted data
without decrypting it.

## Phase 1 — Mathematical Foundations & CPU Reference ✅ (this repo, v0.1)

From scratch, std-only Rust, no external FHE libraries:

- [x] Deterministic PRNG (SplitMix64 + xoshiro256++), Gaussian (Box-Muller),
      ternary and uniform samplers — `crates/umbra-core/src/rng.rs`
- [x] Modular arithmetic (add/sub/mul/pow/inverse, primitive roots) —
      `modarith.rs`
- [x] Forward/inverse NTT (Cooley–Tukey / Gentleman–Sande) with the
      negacyclic ψ-twist for R_q = Z_q[X]/(X^N + 1), proven against the
      naive O(N²) product in tests — `ntt.rs`, `poly.rs`
- [x] RLWE keygen (ternary secret), encrypt / decrypt (binary messages,
      delta = q/2), noise estimation, homomorphic addition and scalar
      multiplication — `rlwe.rs`
- [x] LWE layer (the blueprint's TFHE half): single-bit encrypt / decrypt
      at n = 512 over the same field, homomorphic addition and scalar
      multiplication, noise estimation, and RLWE → LWE **sample
      extraction** (the constant coefficient of an RLWE ciphertext is an
      LWE sample under the ring secret's coefficients — proven in tests
      against the RLWE decryption) — `lwe.rs`. Workspace suite after
      this slice: 26 passed, 0 failed.
- [x] Crypto-agility traits sketched and actually used: `LatticeParams`,
      `NttBackend`, `CiphertextPacker` — `params.rs`
- [x] Workspace scaffold: `umbra-core`, `umbra-cuda` (stub),
      `umbra-node` (local demo binary), `umbra-midnight` (bridge types)
- [x] Architecture critique — `docs/ARCHITECTURE_CRITIQUE.md`

Explicitly **not** in Phase 1: bootstrapping / PBS, ciphertext×ciphertext
multiplication, RGSW, threshold keys, any GPU code, any Compact contract,
any security claim. **LWE key switching** landed in U4 (after Phase 1):
sample extraction moves an RLWE ciphertext down to an LWE sample under
the *same* secret read as a vector; `key_switch` in the LWE module moves
it to a different (usually smaller) secret via a gadget-decomposed
switching key (B = 2^10, l = 3), with the noise budget stated in the
code and measured in docs/evidence/u4.md. The switched sample is
what the PBS path consumes: U4 step 2 landed the CPU prototype of that
path (RGSW external product + blind rotation in `pbs.rs`, identity and
NOT lookups evaluated end to end — extract → blind rotate → extract →
key-switch → decrypt), and U4 step 3 ports the external product to the
GPU behind the `umbra-cuda` seam.

## Phase 2 — CUDA Kernel Optimisation & Benchmarking ✅

Done (evidence: `docs/evidence/hermes-u2.md`, `u3.md`, `u3-batch.md`,
`u4.md` incl. the U4R resident-API section). The historical task list
is `docs/HERMES_BRIEF.md` (HERMES-U1…U3).

- ✅ Evaluation harness comparing existing CUDA FHE backends — TFHE-rs
  (CUDA), PhantomFHE, HEonGPU — on RTX 3090 hardware: VRAM use, PBS
  latency, NTT throughput, all against a CPU baseline from `umbra-core`
  measured on the same machine.
- ✅ PBS / external-product cost profiled with measurements: the
  external product, not the standalone NTT, is the bottleneck the
  critique predicted — the measured end-to-end GPU bootstrap is
  328.2 ms/PBS (U4R), with the sequential blind rotation unable to use
  the batched E=512 external-product shape.
- ✅ Custom fused CUDA NTT kernel (radix and synchronisation strategy
  stated up front; twist fused into the edge stages), behind the
  existing `NttBackend` trait in `umbra-cuda`, bit-for-bit gated
  against the CPU reference; batched and resident external-product
  APIs on top of it.

## Phase 3 — Crypto-Agile Rust Abstraction Layer ✅ (production samplers landed U5 step 4; encrypt-path wiring is the stated remainder)

- Harden the Phase 1 traits into the real abstraction: CPU reference,
  custom CUDA kernels, and future backends interchangeable per job.
- ✅ Parameter sets as immutable, content-addressed, versioned objects;
  every ciphertext and commitment carries its parameter-set id.
  (U5 steps 1, `ParamSet` v1/v2; evidence `docs/evidence/u5.md`.)
- ✅ RNS support: multiple ~30-bit NTT-prime limbs — second limb
  q2 = 897581057 verified prime with CRT recombination exact and the
  product gate green at every N. (U5 step 2; `crates/umbra-core/src/rns.rs`.)
- ✅ Lattice estimator runs against each set (inputs + verbatim
  outputs, classical AND quantum cost models) — recorded in
  `docs/evidence/u5.md` step 3: both sets stay teaching sets; the
  two-limb configuration clears a 128-bit target under both models
  only at N=4096. Threat model:
  `docs/LATTICE_THREAT_MODEL.md` — estimator runs include the quantum
  cost model, production sets carry margin over the minimum, and the
  cryptanalysis frontier is reviewed at every phase gate.
- ✅ Production samplers (U5 step 4, evidence `docs/evidence/u5-step4.md`):
  ChaCha20 CSPRNG over OS entropy (`/dev/urandom` / `BCryptGenRandom`)
  + integer-only CDT discrete Gaussian, in `sampler.rs`, exposing the
  Phase 1 sampler surface. **Stated remainder:** the encrypt paths still
  take the teaching `Rng` — wiring `ProductionRng` into them lands
  after the defect-queue branches merge. Two-limb (RNS-modulus)
  encryption is likewise not implemented: the RNS layer is
  representation + exact multiplication.
- ✅ Known-answer test vectors shared across every backend (the CPU
  reference is the oracle for every GPU gate).

## Phase 4 — Midnight Compact Bridge & Coprocessor Demo ✅ (prototype)

Done as a prototype (evidence: `docs/evidence/u6.md`).

- ✅ Compact contract storing **hash-only commitments** (Compact has
  no FHE types; ciphertexts stay off-chain), asynchronous
  commit → compute → settle job flow in `umbra-midnight`; the
  v1 contract compiled with Compact 0.36.1 (CLI 0.5.3) and was
  **deployed to Midnight Preview** with all commits and the
  settlement verified through the indexer
  (`docs/evidence/u6-preview.md`).
- ✅ Contract v2: requester/worker roles derived in-circuit from a
  private witness secret (not `ownPublicKey()`), OPEN → CLOSED →
  SETTLED / CANCELLED lifecycle with an input cap, and a running
  input-set digest per job; compiled and simulator-tested in CI. Not
  yet redeployed.
- ✅ Bridge commitments are SHA-256 over the ciphertext bytes — the
  same digest the contract stores — replacing the 64-bit placeholder.
- ✅ Eligible, unlinkable contributors: restricted jobs accept only
  contributors in a registrar-managed Merkle tree, proved in zero
  knowledge with a per-job nullifier; simulator-tested in CI.
- Next: redeploy v2 to Preview, contributor removal and a
  non-single-party registrar, and move the toolchain to Compact 0.37 /
  language 0.29.
- Worker flow (in-process prototype, grown from the `umbra-node`
  demos) pulling a job, re-verifying every input commitment before
  any arithmetic, computing off-chain, and settling with an
  attestation that labels itself not-a-proof. A networked worker
  daemon is future work. Verifiable execution starts as attestation
  + spot-check / optimistic re-execution — *not* a claimed ZK proof
  of the FHE evaluation (see critique §5).
- ✅ Demo: an encrypted-tally variant of **Silent Gavel**, the
  sealed-bid auction already live on Midnight Preview in the Midnight
  Dapps work — restricted to addition-only tallying, so the demo is
  honest about what the cryptography can actually do. Winner
  selection via the PBS path is future work.
- Open design problems parked here, not solved silently: threshold
  key generation and smudging noise, worker payment / anti-spam
  economics, metadata leakage through the on-chain footprint, a real
  ≥256-bit commitment hash shared by the Rust prototype and the
  contract, and a re-encryption / key-rotation path for retired
  parameter sets.

## Product completion

The finished-prototype gate — demo end to end, docs coherent with
every claim tied to evidence, honest limits, full suite green on the
test machine, and a phase-gate review against
`docs/LATTICE_THREAT_MODEL.md` — is recorded in
`docs/evidence/product-completion.md`. "Finished" means a finished
**prototype**: no production-FHE claim is made anywhere in this repo
beyond what the U5 estimator runs support.
