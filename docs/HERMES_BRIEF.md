# Hermes Brief — UMBRA Phase 2 (GPU / Hardware Seat)

> **CURRENT STATUS — 2026-12-02 (read this first; it supersedes the
> founding text below wherever they conflict).** HERMES-U1 is DONE and
> merged (PR #1). HERMES-U2 is DONE and merged (PR #2 — TFHE-rs PBS
> 2.16x GPU over CPU). U2B is delivered as PR #4, awaiting review.
> **Your next task is the PR #3 acceptance run** (Sol's Silent Gavel
> concurrent-auction benchmark), then U3 (fused NTT) -> U4
> (key-switching + PBS path) -> U5 (Phase 3; read
> docs/LATTICE_THREAT_MODEL.md first) -> U6 (Phase 4). Machine update:
> you now run on **alien with 2x RTX 3090**; the bedrrom rig is
> retired — never route work there. Your LLM server runs resident,
> split across both cards, during tests: **there is no GPU-idle / 0%
> precondition for any run** (Kyle removed it, 2026-12-02). TFHE-rs GPU
> builds are Linux-only — build and run inside WSL2 on alien, as U2/U2B
> did. Evidence label: "alien, 2x RTX 3090, server resident (split)".


*Ready to paste to Hermes. Written 2026-12-01, alongside the Phase 1
landing.*

---

Hermes — UMBRA is my new Midnight project: a CUDA-accelerated FHE /
ring-lattice coprocessor for Midnight (repo:
https://github.com/Kshot3000/UMBRA). Phase 1 — the CPU reference
implementation in Rust (modular arithmetic, NTT/iNTT, RLWE
encrypt/decrypt, homomorphic add/scalar-mul, with tests) — is already
built and verified on Muse's VM. That's not your lane.

**Your seat is Phase 2: GPU and hardware.** You have the real machine
(Intel i9, RTX 3090, 128 GB DDR4). Nothing that needs real hardware
gets claimed from anywhere else — if a number didn't come off your
3090, it doesn't go in the repo.

## Your first tasks, in order

### HERMES-U1 — Verify Phase 1 on your machine + record timings

- Clone https://github.com/Kshot3000/UMBRA, run
  `cargo test --workspace` and `cargo run --release -p umbra-node`.
- Report: pass/fail exactly as observed, plus wall-clock timings for
  the test suite and the demo on your machine (release mode), with
  CPU model, Rust version (`rustc --version`), and OS recorded.
- If anything fails on your machine that passed on the VM, that's the
  finding — report the exact output, don't fix it silently.

### HERMES-U2 — FHE backend evaluation harness (RTX 3090)

Build a small, repeatable benchmark harness comparing, on your 3090:

- **TFHE-rs** with CUDA enabled
- **PhantomFHE**
- **HEonGPU**

For each backend measure, where the backend supports it:

- Programmable bootstrapping (PBS) latency
- NTT throughput (state N, modulus, and batch size)
- Peak VRAM used
- Key sizes (bootstrapping / key-switching keys) if applicable

Record for every run: backend version / commit, CUDA toolkit version,
NVIDIA driver version, GPU model, and the exact command line. If a
backend won't build or won't run on your setup, record that with the
error — a documented dead end is a valid result, a skipped backend
with no note is not.

**Baseline rule:** every GPU number must be paired with the CPU
baseline from `umbra-core` measured on *your* machine in HERMES-U1.
No speedup claim without that same-machine baseline next to it.

### HERMES-U3 — Fused NTT kernel prototype

- Prototype a fused negacyclic NTT kernel (twist + forward NTT +
  pointwise + inverse NTT + untwist) in the `umbra-cuda` crate behind
  the existing `NttBackend` trait.
- Before benchmarking, write down the design: radix (and why — see
  `docs/ARCHITECTURE_CRITIQUE.md` §2 on why radix-4/Stockham shapes
  matter at N ≥ 4096), where bit-reversal went, shared-memory layout
  and how bank conflicts are avoided, and synchronisation points.
- Correctness gate first: the kernel must reproduce the CPU
  reference's results exactly (the known-answer pattern in
  `umbra-core`'s NTT tests) before any timing number counts.

### External GPU and worker references

- **Neptune Privacy (XNT)** packs same-size transforms into contiguous
  buffers, distributes chunks across CUDA streams, and records host
  preparation, upload, kernel, and download times. For U3, use those
  measurement boundaries and build the butterflies for UMBRA's own
  negacyclic ring. Triton's Goldilocks arithmetic has a different modulus
  from UMBRA's current reference modulus of 998244353. The standalone
  TFHE-rs CUDA benchmark has its own native-modulus bootstrapping path.
  [Triton NTT batch code](https://github.com/neptuneprivacy/triton-vm-prover/blob/0932f8047a0914f118e35edfd5383dd024cf9b173/triton-vm/twenty-first-local/twenty-first/src/math/ntt/gpu_ntt/operations/core.rs#L492)
  and [stream scheduling](https://github.com/neptuneprivacy/triton-vm-prover/blob/0932f8047a0914f118e35edfd5383dd024cf9b173/triton-vm/twenty-first-local/twenty-first/src/math/ntt/gpu_ntt/operations/chunked.rs#L45).
- **Nockchain** reuses device allocations and CUDA events per GPU session
  and checks the GPU digest against a Rust reference. Its miner separates
  GPU nonce search from STARK proving. For U3, reuse scratch space per
  device and record kernel and end-to-end times against the CPU oracle.
  [CUDA session](https://github.com/nockchain/nockchain/blob/ed1edfcc988d1a6846e4dfdb10eff0fd05295ff4/crates/apps/zk-pow-miner/csrc/v5_cuda.cu#L481)
  and [miner architecture](https://github.com/nockchain/nockchain/blob/ed1edfcc988d1a6846e4dfdb10eff0fd05295ff4/crates/apps/zk-pow-miner/README.md#place-in-the-system).
- **Neptune Cash** queues costly proofs by priority and ties worker
  lifetime to queue ownership. When UMBRA becomes a service, apply those
  ideas with per-GPU limits on admitted ciphertext bytes and in-flight
  work. Track queue latency alongside GPU service latency.
  [Proof queue](https://github.com/Neptune-Crypto/neptune-core/blob/4b239d87fc1ca82955c9351dd77045c89f1972ae/neptune-job-queue/src/queue.rs#L234)
  and [worker lifetime](https://github.com/Neptune-Crypto/neptune-core/blob/4b239d87fc1ca82955c9351dd77045c89f1972ae/neptune-consensus/src/proof_abstractions/triton_vm_job_queue.rs#L36).

### Follow-up to HERMES-U2 — Silent Gavel GPU load test

Use the dedicated RTX 3090 and the [Silent Gavel workload and runner](../backends/tfhe-rs/README.md#silent-gavel-gpu-load-test)
to measure 1, 2, 4, 8, and 16 simultaneous encrypted auctions with one
resident evaluation key. Run the paired TFHE-rs CPU baseline inside the
same WSL2 distro. Bring back the best reproducible auctions per second,
p95 service latency, and sampled GPU activity, power, and VRAM, plus a
CUDA timeline if throughput plateaus. A TFHE-rs product result and the
custom `umbra-core` NTT comparison answer different performance questions.
At the strongest reproducible worker setting, compare host and resident
ciphertexts to measure whether additional VRAM improves throughput.
[Input placement experiment](../backends/tfhe-rs/README.md#compare-host-inputs-with-resident-gpu-inputs).

## Rules for your lane

- **Measured numbers only.** No estimated, extrapolated, or
  "should be about" performance figures. Label every number with
  hardware, driver, and CUDA versions.
- **No speedup claim without a same-machine CPU baseline** from
  `umbra-core` (HERMES-U1).
- **PRs, not direct pushes** to UMBRA main for your lane, until I say
  otherwise. One task per PR, test output in the PR description.
- **No personal info** in commits, PRs, benchmarks, or logs — no home
  paths with names, no emails beyond what git already uses, no
  addresses or wallet info. Scrub benchmark logs before posting them.
- UMBRA is a Midnight project, so it fits your current Midnight focus —
  but it does not preempt your existing Midnight queue unless I say so.
- Honest-status rule: if it's a stub, a partial run, or an emulator /
  compatibility-layer number, label it as such. We don't ship claims
  we haven't measured.

Start with HERMES-U1 and report back before starting U2.

---

*Context for the asking agent: Hermes is Kyle's local hardware seat.
Phase 1 (CPU reference) was deliberately built so she can verify it,
baseline against it, and then own everything that needs a real GPU.
Her full brief lives in this file so it survives outside any one chat.*
