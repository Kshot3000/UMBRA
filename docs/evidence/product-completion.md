# Product completion pass — finished-prototype gate (2026-12-03)

This doc records the PRODUCT COMPLETION PASS for UMBRA: the gate that
closes Phases 1–4 as a **finished prototype**. "Finished" means
exactly what this doc verifies — no production-FHE claim is made
anywhere in this repo beyond what the U5 estimator runs support.

Verification below was run on alien on the completion branch's code
tree, head `e79af7a` (this doc's own commit and the threat-model log
entry are documentation-only). Machine label: **alien, 2× RTX 3090,
server off (full machine)** — WSL octanode, rustc 1.100.1,
CUDA 13.0. Logs: `/root/completion-verify-20261203-1016.log` and
`/root/completion-verify2-20261203-1019.log` on alien (run lock held
for both runs, released after each).

## Gate checklist

| Gate item | Result |
|---|---|
| Silent Gavel coprocessor demo end to end against the bridge prototype | ✅ Re-run this gate: `umbra-tally-demo` (release) — 5 commitments posted, worker settle, decrypted total **397 (expected 397)**, commitments identical to `docs/evidence/u6.md`, "demo OK: commit -> compute -> settle verified end to end" |
| README and docs describe the whole product coherently, every performance/security claim tied to an evidence doc | ✅ README status table rewritten: each row names its evidence doc (U3/U4/U4R/U5/U6, HERMES-U2/U2B); ROADMAP phases 2–4 marked done with the same evidence links; HERMES_BRIEF marked historical with the full merged-PR record |
| Honest limits stated | ✅ README "Limits" section: teaching parameters only; placeholder commitment hash + attestation-not-a-proof; tally adds only; no threshold decryption, key rotation, or worker economics; GPU bootstrap's extraction/key-switch steps are CPU and unclaimed |
| HERMES_BRIEF and board currency | ✅ HERMES_BRIEF current-status header records every task through U4R as done/merged and points here; the queue in the feeder addendum is exhausted through U4R |
| Full suite green on alien, exact tree | ✅ `cargo test --workspace` **51 passed / 0 failed** (umbra-core 42, umbra-cuda 3, umbra-midnight 6, rest 0-test binaries/doc-tests); `cargo test --workspace --features umbra-cuda/cuda` **52 passed / 0 failed** (umbra-cuda 4 incl. the resident gate) |
| Phase-gate review against the lattice threat model | ✅ Below — commitment by commitment |

## Phase-gate review vs `docs/LATTICE_THREAT_MODEL.md`

The eight binding commitments, assessed at this gate:

1. **Crypto-agility by construction — MET.** Parameter sets are
   versioned, content-addressed objects (`ParamSet` v1/v2); every
   ciphertext and commitment carries its `params_id`; cross-set reads
   are rejected by `params_match`, cross-set addition panics, mixed
   bridge inputs are refused with `ParamsMismatch` (U5/U6 evidence).
   Swapping the active set requires no code change outside the
   parameter object.
2. **Estimator-gated parameters, quantum model included — MET.**
   Classical and quantum (BDGL16) estimator runs are recorded in
   `docs/evidence/u5.md` step 3 with raw logs in
   `docs/evidence/runs/`. Labels are quoted as the minimum across
   models: the two-limb configuration clears a 128-bit target under
   both models **only at N=4096** (classical 2^240.6, quantum
   2^222.1); at N=1024/2048 it does not (quantum 2^53.2 / 2^105.0).
3. **Margin over minimum — MET by non-claim.** No set in this repo is
   designated a production set, so no margin claim is owed or made.
   The only configuration that clears 128-bit under both models
   (two-limb, N=4096) clears it with ~94 bits of quantum-model
   headroom; every smaller configuration stays labelled teaching.
4. **Small-noise caution — MET.** σ = 3.2 (the repo's standing
   Gaussian width) is the value the estimator runs were priced with;
   no parameter set introduced an unusually small noise rate, so no
   special dual-attack justification was triggered at this gate.
5. **Threshold decryption as defense in depth — NOT IMPLEMENTED.**
   Design discussion only (critique §4). Recorded as an open limit in
   the README; nothing in the prototype's security story relies on it.
6. **Hash commitments ≥256-bit — NOT MET in the prototype.** The Rust
   bridge commitment is a 64-bit placeholder hash and the Compact
   contract stores caller-supplied 32-byte digests; the two are not
   yet the same hash. This is a named production blocker (README
   Limits, U6 scope), not a quiet gap: the prototype's commitments
   provide no production integrity claim.
7. **No immortal ciphertexts — NOT IMPLEMENTED.** No re-encryption /
   key-rotation path exists yet; it is a parked Phase 4 design
   problem. The prototype encrypts no long-lived or real data
   (teaching sets, demo values only), so no ciphertext is stranded
   under retired parameters by this gate.
8. **Standing watch — MET at this gate.** This review is the
   phase-gate review the commitment requires; it is also entered in
   the threat model's review log. No material change in the attack
   picture since the 2026-12-02 review was found in the repo's own
   sources at this gate: the four formalized results remain
   asymptotic, with no practical break of deployed parameter sets.

**Gate verdict:** the prototype is finished *as a prototype*. The
three unmet commitments (5, 6, 7) and the one unimplemented Phase 3
item (production samplers) are the honest boundary of the product:
they are stated in the README, the roadmap, and here — and any future
production claim must close them first, with fresh estimator runs
under commitment 2.

## What "finished product" claims, in one paragraph

UMBRA today is a complete, measured FHE coprocessor prototype for
Midnight: a from-scratch RLWE/LWE core, a fused CUDA NTT with batched
and resident external-product APIs, a measured end-to-end GPU
bootstrap (**328.2 ms/PBS**, U4R — replacing the retired derived
estimate), versioned RNS parameter sets gated by classical + quantum
lattice-estimator runs, and a Compact bridge prototype whose Silent
Gavel addition-only tally runs commit → compute → settle end to end.
It does not claim production security, a deployed contract, winner
selection, threshold decryption, or a ≥256-bit commitment scheme.
