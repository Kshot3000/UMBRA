# U5 step 4 — Sol sampler-review follow-up (S1 / S2 / S3 + Windows length)

Stacked on PR #64 (`650b1c1`). This follow-up does NOT change #64's
gated head; it is a separate head for Sol's re-review, exactly as her
review on #64 directed ("Keep this a separate follow-up at a new
reviewed head"). It merges only after #64 lands and this branch is
rebased onto the merged result.

## Findings addressed

- **S1 — deterministic Gaussian failure for tiny positive sigma.**
  `CdtGaussian::new(1e-200)` was accepted, but `2.0 * sigma * sigma`
  underflowed to `0.0`; at `x = 0` the weight was `0/0 = NaN`, the
  table became `[0, 0, u64::MAX]`, and every draw returned `+1`.
  Reproduced VM-side before the fix: the new regression test failed
  with `left: 1, right: 0` on the #64 tree. Fix: weights are computed
  from the scaled coordinate `z = x / sigma` as `exp(-0.5 * z * z)`
  (weight at `x = 0` is exactly 1 for every accepted sigma), and
  construction now refuses a non-finite / non-positive total or a
  non-monotone cumulative table with a typed `SamplerError`.
- **S2 — secret state exposure.** `ChaCha20Rng` and `ProductionRng`
  derived `Clone` (duplicates the future stream) and `Debug`
  (printed the key, nonce, counter and cached keystream in full —
  reproduced VM-side before the fix). Both derives are removed;
  `Debug` is implemented manually and redacted. No other code in the
  workspace cloned either type (checked by grep on the #64 tree).
- **S3 — precision wording.** The CDT type and module docs now state
  plainly: thresholds are stored as u64 values, but construction is
  binary64 (~53 significant bits); "64-bit" describes draw/threshold
  storage, not a statistical-distance bound, and none is claimed.
  Teaching-grade boundary unchanged.
- **Windows edge.** `os_random_bytes` cast `buf.len() as u32` for
  `BCryptGenRandom`; it now fills in 1 MiB chunks with a checked
  `u32::try_from` per chunk, so an oversized buffer can never appear
  successfully filled after truncation. (Code-reviewed only — this VM
  is Linux; the Windows path is not compiled here.)

## New tests (all in `sampler.rs`)

- `cdt_tiny_positive_sigma_is_zero_centred_not_nan` — 10,000 draws at
  sigma `1e-200` are all exactly 0.
- `cdt_table_is_symmetric_and_monotone` — cumulative bounds are
  non-decreasing, last bound is `u64::MAX`, and a `u64::MAX` draw
  lands at the top of the support, across sigmas
  `1e-200 / 0.5 / 3.2 / 10.0`.
- `cdt_extreme_draws_land_at_support_ends` — boundary draws and
  monotonicity of sampling in the uniform draw.
- `secret_rng_debug_output_is_redacted` — `Debug` output for both
  RNG types contains the redaction marker and no key material.

## Verification (VM-side, CPU-only — NOT an alien gate)

- Before the fix, the two new regression tests failed on the #64
  tree exactly as Sol described (tiny-sigma draw `+1`; key printed
  by `Debug`).
- After the fix: `cargo test -p umbra-core sampler::` — 13 passed /
  0 failed. Full workspace `cargo test --workspace` — 68 passed /
  0 failed (umbra-core 59, plus 3 + 6 in the other crates with
  tests; log retained by the coordinator).
- No alien execution was run or claimed. Hermes' gate on #64 at
  `650b1c1` is unaffected and still governs #64.

## Rebase onto merged #64 (coordinator, 2026-12-05)

- PR #64 merged (main `7cd5f15`); Hermes' alien gate on #64 PASSED.
  This follow-up was cherry-picked unchanged onto current main —
  code tree `914414bc7646894afdd817d6351c63c5f71ff8ed`
  (single commit, same code diff: `sampler.rs`; the pushed head
  differs from the tested tree only in this evidence addendum).
- VM-side re-verification on the rebased code tree (CPU-only, NOT
  an alien gate): `cargo test --workspace --release` →
  **118 passed / 0 failed** (umbra-core lib 109, umbra-cuda 3,
  umbra-midnight 6, remaining suites 0 tests); sampler module
  13/13, including `cdt_tiny_positive_sigma_is_zero_centred_not_nan`
  (S1) and `secret_rng_debug_output_is_redacted` (S2).

Credit: kshot
