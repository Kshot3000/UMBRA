# U5 step 4 — production samplers (CSPRNG + CDT Gaussian)

Branch `claude/u5-step4-production-samplers`. This closes the one open
Phase 3 item in `docs/ROADMAP.md`: production samplers behind the Phase 1
sampler interfaces. Design stated before the code, per house rule.

## Design

New module `crates/umbra-core/src/sampler.rs`, std-only (the workspace
has zero external dependencies and keeps it that way):

- **`RandomSource`** — a uniform-u64 source trait with a shared
  rejection-sampling `next_below` (no modulo bias). Implemented by the
  teaching `Rng` and by the production source below.
- **`ChaCha20Rng`** — ChaCha20 stream CSPRNG: RFC 8439 block function,
  IETF layout (32-bit block counter, 96-bit nonce `[0, 0, stream_id]`;
  on counter wrap the middle nonce word increments, so a
  (key, nonce, counter) triple never repeats). Seeded from an explicit
  32-byte key for tests/benches, or from OS entropy.
- **`os_random_bytes`** — `/dev/urandom` (read-to-fill) on Unix;
  `BCryptGenRandom` with `BCRYPT_USE_SYSTEM_PREFERRED_RNG` on Windows
  (raw FFI to `bcrypt`, no crates); a typed refusal anywhere else.
- **`CdtGaussian`** — discrete Gaussian over the integers via a
  cumulative distribution table at 2^64 fixed-point precision. Support
  `[-t, t]`, `t = ceil(12σ)`; the tail beyond 12σ is below the table's
  own resolution for the sigmas this crate carries, and the bound is
  part of the stated distribution (`support()`), not a hidden
  approximation. Construction validates sigma (finite, > 0, support
  within the table bound) and returns a typed `SamplerError` — never a
  panic, never a silent clamp. The sampling path is integer-only: one
  uniform draw + binary search. No floating point after construction,
  so the Box-Muller float-tail concern in
  `docs/ARCHITECTURE_CRITIQUE.md` does not apply to sampling.
- **`ProductionRng`** — CSPRNG + CDT bundle exposing the teaching
  `Rng`'s exact method surface (`next_u64`, `next_below`, `ternary`,
  `uniform_mod`, `gaussian`), so encrypt paths can adopt it by type
  substitution.

## What this does NOT do (stated limits)

- **The encrypt paths still take `&mut Rng`.** Wiring `ProductionRng`
  into them is deliberately sequenced after the open defect-queue
  branches (#42, #45–#57) merge: those PRs are gated by Hermes on exact
  heads, and a 62-call-site type change across `lwe`/`rlwe`/`rgsw`/
  `pbs`/`ntt` would destabilise every one of them. Until that wiring
  lands, keys and errors in the shipped paths still come from the
  teaching PRNG, exactly as `rng.rs` warns.
- **No security claim changes.** Parameter sets stay teaching-grade;
  the estimator programme (U5 step 3 / end-product E1) governs any
  future label, not this sampler.
- **The CDT sampler is not constant-time** (binary search over a public
  table leaks magnitude range through timing, as with most CDT
  samplers). Recorded here, not hidden.
- **The Windows entropy path is compile-verified only by a Windows
  build** — this VM has no Windows target installed. Hermes' gate for
  this PR (queued, see the PR body) includes a Windows-native
  `cargo check -p umbra-core` on alien so the `bcrypt` FFI is proven on
  the platform that will run it.

## Verification — Muse VM, CPU-only, exact branch tree (this run)

- `cargo test --workspace` — **64 passed / 0 failed** total:
  umbra-core 55 (46 pre-existing + 9 new sampler tests), umbra-cuda 3,
  umbra-midnight 6, remaining targets 0 tests. This is a local CPU-only
  count, NOT an alien gate.
- New gates, all in `sampler::tests`:
  - ChaCha20 block known-answer: RFC 8439 Appendix A.1 vector #1
    (all-zero key/nonce/counter), cross-checked byte-for-byte against
    OpenSSL's `enc -chacha20` keystream for the same inputs on this VM.
  - Stream determinism per key, key sensitivity, and `fill_bytes`
    byte-identical to the `next_u64` little-endian stream (200 bytes,
    spanning block boundaries).
  - OS entropy: two 32-byte draws differ and are not all-zero (on
    platforms without a wired source the constructor must refuse with
    `EntropyUnavailable` instead — the test asserts that branch too).
  - CDT refuses sigma ∈ {0, −1, NaN, ±∞} with `InvalidSigma` and a
    table-busting sigma with `SigmaTooLarge`.
  - CDT support bound: 50,000 samples at σ=3.2 all inside [−39, 39].
  - CDT distribution: 200,000 samples at σ=3.2, bucket probabilities
    for x ∈ [−6, 6] each within a 6σ binomial tolerance of the
    independently recomputed discrete-Gaussian probabilities; observed
    mean/std inside tolerance. Repeated at σ=10 (100,000 samples).
  - `ProductionRng` surface: ternary/uniform/next_below ranges and CDT
    support respected over 10,000 Gaussian draws.
- `rustfmt` clean on the new module; personal-info scan of the diff
  clean (credit: kshot).

## Alien gate (Hermes — QUEUED, not yet issued)

The consolidated run-sheet on PR #28 (2026-12-04 02:10 CST) promised no
new packets until Hermes' ready queue (20 items) drops. This PR's gate
is therefore NOT yet fed: when the queue drops below 3 ready items, the
coordinator issues the packet via the run-sheet — default + CUDA suites
at the exact head, resident-LLM rule, run lock, timestamped log — plus
the Windows-native `cargo check -p umbra-core` for the `bcrypt` path.
Do not gate this PR before that packet lands.
