# Post-release audit remediation (2026-12-03) — SOL-UMBRA-01…08

Sol's independent release audit of the finished prototype returned
**CONDITIONAL FAIL**: every headline measurement and all 18
lattice-estimator results passed; the findings were
wording/scope/code-hardening class. This document is the remediation
record. It is **not a self-certification**: the remediation PR goes
back to Sol for independent re-verification, and the release stands
or falls on that re-check.

- Audited baseline: `a152aa5` (main at remediation start; no
  intervening changes were present when the branch was cut).
- Branch: `claude/sol-remediation`.
- Out of scope by assignment: the issue-#19 dual-GPU Silent Gavel
  bench itself (it runs after this PR as its own packet). The
  dual-card NTT record (SOL-UMBRA-07) is in scope and included.

## Resolution matrix

| Finding | Resolution |
|---|---|
| **SOL-UMBRA-01** (HIGH) Crypto-agility | **Fixed in code.** `ParamSet` fields are private and validated at construction; `RlweParams` fields are crate-private with accessor reads. New `RlweParams::identity()` covers set + ring degree + q + root + σ; ciphertexts are stamped with it and `params_match` compares it. Compatibility is enforced in RLWE (decrypt/phase gate), LWE (ciphertexts carry `LweParams::id`; add/scalar-mul/decrypt check it; the key-switching key records its target identity and `key_switch` verifies it), RGSW (external product asserts input + every row against the params identity), PBS (blind rotation asserts every BSK row), RNS (configuration id now hashes limb identities + degree), and the bridge (explicit ring-degree check → `BridgeError::RingDegreeMismatch`, ahead of the identity check, so even a forged-stamp ciphertext is refused as an error — never a panic). The fixed modulus registry at the backend seam is replaced by `RlweParams::reconstruct`: registered sets match exactly, anything else becomes an honest ad-hoc version-0 set — a foreign `LatticeParams` over q=12289 now multiplies correctly through `CpuNtt` instead of panicking. Tests: `crates/umbra-core/tests/param_agility.rs` (13 tests, external-crate view) + 3 new bridge tests. Parameter swapping is demonstrated across RLWE roundtrip/add and the RGSW external product under **both** registered sets, the RNS pair, and the bridge tally under v2. **Scope limit (stated, not hidden):** the LWE/PBS layer is bound to the v1 modulus by construction (extraction requires the shared field); it carries and enforces identity but has no second set to swap to. Commitment 1's label is reassessed in `product-completion.md`: MET for the prototype on this evidence, with that limit. |
| **SOL-UMBRA-02** (HIGH) Retired PBS estimate | **Fixed.** The expanded EP panel in `docs/umbra.js` no longer presents the retired ~158 ms / ~9× derived estimate as awaiting measurement; it presents the accepted U4R measurement (**328.2 ms/PBS vs ~1.40 s CPU, ≈4.3×**). The estimate paragraph in `docs/evidence/u4.md` is marked RETIRED in place. Regression assertions in `scripts/test_website.cjs` fail if the retired figure or the "awaiting measurement" framing returns, or if the measured figure disappears. |
| **SOL-UMBRA-03** (HIGH) Small-noise assessment | **Documented.** `docs/evidence/u5.md` remediation addendum: relative noise rates (v1 α ≈ 2^-28.2, v2 α ≈ 2^-28.1, hypothetical two-limb α ≈ 2^-58.0), assessed against the dual-attack literature — the dual attack is the binding attack in the estimator tables at N≥2048 and was priced in; the two-limb instance is explicitly hypothetical (no encryption over Q is implemented; RNS is representation + multiplication); an estimator result is stated not to be a proof of production security. Commitment 4 reassessed as MET-as-process for the implemented sets, with the justification burden for any future small-α set recorded. |
| **SOL-UMBRA-04** (MEDIUM) Key-traffic accounting | **Corrected.** `docs/evidence/u4.md` key-traffic paragraph, `docs/lab-data.js` EP note, and the `gpu_external_product` doc comment in `umbra-cuda` now state the true accounting: 49,152 B of distinct key data; the batched shape clones the rows per ciphertext (E=512 → 25,165,824 B of uploads); only the U4R resident API uploads once. Measured timings untouched. |
| **SOL-UMBRA-05** (MEDIUM) Website refresh | **Done.** Whole site, not just the pin: finished-research-prototype status in the hero and status line; Phase 2/3/4 cards marked complete (Phase 3 "within stated limits"); the milestone panel now carries the completion gate (estimator summary, measured bootstrap, tally 397, open blockers); the security panel states the estimator boundaries incl. the unlabelled n=512 LWE layer; the Silent Gavel section explicitly distinguishes the standalone TFHE-rs auction benchmark from UMBRA's native addition-only tally; snapshot pin advanced to `a152aa5` (advances again to the remediation merge in the follow-up refresh, per the living-snapshot rule). |
| **SOL-UMBRA-06** (MEDIUM) Benchmark attribution | **Corrected.** README status table and ROADMAP Phase 2 now state: TFHE-rs was measured (2.16× PBS on the retired bedrrom rig); PhantomFHE/HEonGPU were assessed and excluded, not benchmarked; the Silent Gavel 19.4× belongs to alien, one RTX 3090, LLM server off. Machines/workloads are never blended in the corrected text. |
| **SOL-UMBRA-07** (MEDIUM) Dual-card NTT evidence | **Preserved, with one outstanding step.** `docs/evidence/dual-gpu.md` records the 2026-12-02 run: configuration, GPU mapping (by device index; UUIDs were not recorded), correctness gates, per-card and combined figures (2,410,901 products/s at N=1024; 907,219 at N=4096), scaling math (2.00× / 1.85× vs the single-card probe), and the no-utilisation-claim caveat. Figures are labelled **unverified-for-promotion**. Outstanding: the raw logs (`/root/dual-gpu0.log`, `/root/dual-gpu1.log`, `/root/smi-dual.log` on alien) still need to be attached verbatim under `docs/evidence/runs/` — see "Outstanding" below. |
| **SOL-UMBRA-08** (MEDIUM) Estimator interpretation | **Corrected.** The `u5.md` addendum, README, ROADMAP and `product-completion.md` now state the scope precisely: single-limb v1/v2 also clear the modelled 128-bit target at N=2048/4096 under both models; two-limb N=4096 is the only **two-limb** configuration clearing it; all sets remain teaching-grade; and the estimator's scope vs the separate n=512 LWE layer is addressed explicitly (not estimated, no label claimed). |
| Additional: commitment 8 review | **Performed.** Literature check recorded in the threat-model review log: Chen's 2024 quantum-LWE claim (ePrint 2024/555) was withdrawn by its author after the Step 9 bug (found by Wu and, independently, Vidick) and remains withdrawn; dual-attack cost models remain debated at the few-bit level in both directions; no result changes any `u5.md` label or requires a parameter action. The pinned estimator (67e4e7d) remains the basis of the recorded numbers. |
| Additional: ambiguous quickstart | **Fixed.** README, the website quickstart, and this repo's docs now name the binary explicitly (`cargo run -p umbra-node --bin umbra-node`); `umbra-node`'s stale "(umbra-cuda is a stub)" demo line is corrected. |
| Additional: amortized timing labels | **Done.** `docs/evidence/u3-batch.md` (method note + table header), `docs/lab-data.js` batch header ("amortized"), and the site's batch panel footnote all label µs/product figures as amortized throughput-derived values, never latencies. |
| Additional: raw completion/U4R logs | **Outstanding** — see below. |
| Additional: repo-wide stale-claim audit | **Done.** Sweep covered the retired estimate (only in explicitly-retired contexts), stub claims (the U1 evidence record quotes its own era's demo output and says so — historical record, left intact), key-upload claims, and phase-status wording across README/ROADMAP/website/evidence. |

## REVERIFY-2 round (2026-12-03, second remediation commit)

Sol's REVERIFY-2 failed head `e8d60f0` on SOL-01 (identity
enforcement incomplete), SOL-03 (one docs claim), SOL-05/SOL-07
(merge integration against newer main). This round:

- **Rebased onto current main** (`73e0a49`): the Preview deployment
  copy and site pins from #37/#40/#44 and main's complete DUAL-1
  record (raw logs, dated driver) are preserved verbatim;
  `docs/evidence/dual-gpu.md` is main's version, not the PR's
  earlier incomplete same-named file. The batch-512 rows are the
  sum of concurrent per-card kernel probe rates (N=1024:
  1,204,046 + 1,206,855 = 2,410,901 products/s; N=4096:
  434,808 + 472,411 = 907,219), not a shared-window measured
  application rate.
- **SOL-01 (core)**: `KeySwitchKey` now records the expected
  **source** identity as well as the target; `key_switch_keygen`
  takes the source `LweParams` explicitly and `key_switch` refuses
  a ciphertext whose stamp is not exactly that source identity —
  a v2-extracted sample (same dimension, q2 stamp) is rejected
  before any switching arithmetic. `blind_rotate` and `pbs_keygen`
  now enforce the documented v1-only PBS boundary
  (`params.set_id() == v1`) and `blind_rotate` requires the input
  sample to carry exactly the identity extraction under those
  parameters stamps. Negative tests for all three paths are in
  `crates/umbra-core/tests/param_agility.rs` and the `pbs` test
  module.
- **Claim correction**: secret keys (`SecretKey`, `LweSecretKey`)
  are **not** stamped — an earlier summary said "every key is
  stamped", which was wrong. What is stamped: ciphertexts (RLWE,
  LWE, RGSW rows) and RNS polynomials; evaluation keys record the
  identities they were generated for (KSK: source + target; BSK:
  via its stamped RGSW rows). The FNV-1a ids are compatibility
  content addresses, **not** authenticated identity: they catch
  cross-set misuse, and no surface may claim they resist a
  deliberately forged stamp.
- **SOL-03**: `docs/evidence/u5.md` corrected — dual attacks were
  priced in every row and are often binding at N ≥ 2048, but the
  v2 N=4096 quantum cheapest row is `bdd` 2^467.2, not
  `dual_hybrid`.
- **PBS-streams UI**: the streams detail record no longer says
  "Per-op mean"; it says "Amortized ms/op" — the figure is
  reciprocal throughput, not a service-latency measurement.

Still open in this PR after this round (tracked for REVERIFY-3):
the umbra-cuda batched/resident EP identity binding (SOL-01 part
2) and the RNS configuration stamping + bridge typed modulus
error (SOL-01 part 3). **Both closed in round 3, below.**

## REVERIFY-2 round 3 (2026-12-03, third remediation commit)

- **SOL-01 part 2 — GPU batched/resident EP identity binding.**
  `ResidentKey` now records the full parameter identity, ring
  degree and modulus it was created under. Creation
  (`from_rgsw` / `from_bootstrapping_key`) validates every row of
  the key material against the presented parameters — full
  identity, degree, per-polynomial modulus, one shared gadget —
  and `create` gates the flat-key extent (exactly
  `rgsw_count · 4 · levels · N` coefficients) before the FFI call
  that copies it into the handle's device allocation.
  `external_product_at` re-checks the presented parameters and
  ciphertext against the handle's bound identity, and the index
  against the resident count, BEFORE decomposing digits or calling
  the FFI — a mismatch is the typed `CudaError::IdentityMismatch`,
  never a device buffer-extent failure. The batched EP
  (`gpu_external_product_batch`) applies the same binding to the
  key and every input ciphertext before building its pair list,
  and `gpu_blind_rotate_resident` checks the handle against the
  rotation parameters up front. Negative tests (CUDA suite):
  key material refused at creation under another set and another
  degree; a live handle refusing wrong-degree parameters,
  wrong-set parameters, a foreign-set ciphertext and an
  out-of-range index pre-FFI; the batched EP refusing a mixed-set
  batch and foreign key material. The creation-refusal tests are
  host-side and need no device; the handle tests run in the alien
  CUDA gate.
- **SOL-01 part 3 — RNS configuration stamping.** `RnsPoly` now
  carries the id of the configuration it was built under (the
  round-2 claim that RNS polynomials are stamped is true of the
  code from this commit). `crt_combine` and `rns_poly_mul` check
  the carried id against the presented configuration AND each
  limb's own degree and modulus before touching residues — limb
  count alone no longer admits a same-count foreign configuration
  (e.g. the two limbs in opposite order). Negative tests: foreign
  configuration at combine and at multiply, tampered limb modulus
  under a matching configuration id.
- **SOL-01 part 3 — bridge typed modulus error.** `execute_job`
  now checks the moduli the input polynomials themselves carry,
  after the degree and stamp checks and before any arithmetic: a
  forged-stamp input over a foreign modulus returns the new typed
  `BridgeError::ModulusMismatch` instead of reaching `Poly::add`'s
  modulus assertion. Negative test: honest commitment, right
  degree, right stamp, foreign modulus → typed error, no panic.
- **Local verification (Muse VM, CPU-only — not the alien
  seat):** `cargo test --workspace` (default features) **81
  passed / 0 failed** (umbra-core lib 52 incl. 4 new RNS tests,
  param_agility 16, bridge 10 incl. the new modulus test, eval 3);
  tally demo OK (397); website test PASS (57 IDs, 84 references).
  The `cuda` feature was type-checked locally with a stub nvcc
  (`cargo check -p umbra-cuda --features cuda --tests`, clean, no
  new warnings) — that is a compile check only; the CUDA suite
  itself runs in Hermes' alien gate on the exact pushed tree.

## Verification record

**Local (this remediation session, Muse VM — CPU-only, NOT the
alien test seat):**

- `cargo test --workspace` (default features): **67 passed /
  0 failed** — umbra-core 42 unit + 13 new `param_agility`
  integration tests, umbra-cuda 3, umbra-midnight 9 (6 pre-existing
  + 3 new bridge tests). Baseline on `a152aa5` was 51 workspace
  tests; the remediation adds 16 and breaks none.
- `cargo run -p umbra-node --bin umbra-tally-demo`: total **397
  (expected 397)**, "demo OK" — with the widened identity the demo
  prints `params_id=0x072e194ffb5b5b7a`; commitment values differ
  from the U6 record for the same seeded inputs (the identity is
  part of the committed bytes), the total is unchanged.
- `node scripts/test_website.cjs docs`: **PASS** (56 unique IDs, 84
  anchor/asset references, benchmark math, CSV exports, remediation
  regressions).
- Rendered-site inspection (headless Chromium, local `file://`
  render, DOM readback): hero/status show the finished-prototype
  state; the expanded GPU-external-product panel shows the measured
  U4R text and the corrected key-traffic note; the rendered body
  contains no occurrence of the retired estimate figure and none of
  the "awaiting measurement" framing; roadmap phase tags read
  Complete / Complete within stated limits / Prototype complete.
- Raw local log: `docs/evidence/runs/remediation-local-20261203.log`.

**Outstanding at PR time (not optional — required before this
remediation can be called verified):**

1. **Alien verification of the exact PR tree, both modes** —
   `cargo test --workspace` and
   `cargo test --workspace --features umbra-cuda/cuda` on alien
   (WSL octanode, per-branch checkout, run lock held), plus the
   tally demo on alien. The remediation agent's session did not
   hold the network permission the SSH route to alien requires
   (`other_tcp` denied at the runtime proxy), so these runs could
   not be executed by it; the local results above are recorded as
   local and are **not** a substitute. The cuda-feature gate matters
   most: the resident-EP and GPU-PBS bit-for-bit gates only execute
   with a device present.
2. **Raw log attachments from alien** — verbatim copies under
   `docs/evidence/runs/`: `dual-gpu0.log`, `dual-gpu1.log`,
   `smi-dual.log` (SOL-UMBRA-07), and the completion/U4R/U6
   verification logs (`completion-verify-20261203-1016.log`,
   `completion-verify2-20261203-1019.log`,
   `u4r-verify-20261203-0907.log`,
   `u4r-workspace-cuda-20261203-0909.log`,
   `u6-verify-20261203-0840.log`, `u6-compact-20261203-0838.log`,
   all at `/root/` on alien). Same permission blocker as (1).
3. **Rendered-site inspection** — done locally (headless render +
   DOM readback, including the expanded EP benchmark panel; see the
   verification record above). A human visual pass over the deployed
   site remains possible after merge but is not required to
   evaluate the findings.

## Outstanding limitations (unchanged by this remediation)

- Production samplers (CSPRNG + CDT/Knuth–Yao) remain unimplemented
  (U5 step 4); every parameter set remains teaching-grade.
- Threat-model commitments 5 (threshold decryption), 6 (≥256-bit
  commitments) and 7 (key rotation) remain NOT implemented / NOT
  MET — stated limits, blockers for any production claim.
- The LWE/PBS layer has no second parameter set (v1-modulus bound,
  recorded under SOL-UMBRA-01) and no estimator coverage (recorded
  under SOL-UMBRA-08).
- The dual-card NTT figures remain unverified-for-promotion until
  the raw logs are attached and Sol re-checks them.
- No new promotional claims, production-security declarations, or
  deployments are made by this remediation.
