# Lattice Threat Model & UMBRA's Protections

Why this document exists: UMBRA's security rests on the hardness of
LWE/RLWE. That hardness is a moving research frontier — most visibly the
four papers formalized in Lean 4 at
<https://github.com/anthropics/formal-math/tree/main/lattices>
(Anthropic research artifact, Apache 2.0, not maintained). This document
records what that work does and does not show, and the concrete
protections UMBRA commits to in response. It is required reading for the
Phase 3 parameter work (HERMES-U5).

## What the formalized results actually say

| # | Result (short form) | Relevance to UMBRA |
|---|---|---|
| 1 | Quasi-polynomial **quantum** algorithms for integral and **module** lattices (incl. search Module-LWE at stated regimes) | The attack-side frontier for the exact problem family RLWE/Module-LWE belongs to. |
| 2 | Approximate search SVP reduces to SIS and SIVP, and quantumly to LWE and GapSVP | Tightens the reduction web: the problems stand or fall closer together than older looser reductions suggested. |
| 3 | A converse of the dual attack; quantum equivalence of SIVP and LWE at small noise rates | Directly about LWE at **small noise** — the regime FHE parameter choices must treat with care. |
| 4 | Public-key encryption from GapSVP within Õ(n), classically, via a reduction to decision LWE | The defensive direction: LWE-based encryption tied to GapSVP with better parameters. |

## The honest risk read (do not overstate, do not understate)

- These are **asymptotic** results. The source itself states the
  algorithms are **not practical for the parameter sets of ML-KEM and
  ML-DSA**. Nothing in this work breaks any deployed lattice scheme or
  any parameter set UMBRA would seriously propose.
- What they change is the **margin question**: how much headroom a
  parameter set carries above the best known attack, and how fast that
  headroom could shrink. Paper 3's small-noise equivalence is the
  sharpest item for FHE, where noise rate is a design dial, not a given.
- The correct response to a moving frontier is not a bigger claim — it
  is **agility, margin, and monitoring**. Those are the protections
  below, and they are commitments, not aspirations: U5's acceptance
  criteria test them.

## UMBRA's protection commitments

1. **Crypto-agility by construction (Phase 3).** Schemes, parameter
   sets, and backends sit behind the Phase 1 traits (`LatticeParams`,
   `NttBackend`, `CiphertextPacker`). A parameter regime that weakens
   is replaced by shipping a new versioned parameter set — never by
   redesigning the system. *U5 acceptance test:* swap the active
   parameter set with zero code changes outside the parameter object.
2. **Estimator-gated parameters, quantum cost model included.** No
   parameter set is described as secure without a lattice-estimator run
   recorded in the evidence doc, and the run must include the quantum
   sieving cost model — not classical Core-SVP alone. Target security
   is quoted as the *minimum* across classical and quantum models.
3. **Margin over minimum.** Production-intended parameter sets carry
   headroom above the estimator minimum for their claimed level
   (the exact bit margin is set in the U5 packet and recorded with the
   set). Teaching-grade sets (everything in Phase 1–2 today) are
   labelled teaching-grade everywhere they appear — no exceptions.
4. **Small-noise caution (Paper 3).** Noise rate is a security
   parameter, not a performance dial to minimize. Any parameter set
   with an unusually small noise rate requires an explicit written
   justification against the dual-attack literature in its evidence
   record.
5. **Threshold decryption as defense in depth.** No single node ever
   holds a whole key (ARCHITECTURE_CRITIQUE §4). A lattice break alone
   does not hand an attacker the network's shared state history in
   usable form without also defeating the threshold protocol and the
   on-chain commitment layer.
6. **Hash commitments stay conservative.** On-chain commitments are
   hashes only; use ≥256-bit hash output so Grover-class quantum
   search leaves ≥128-bit effective security.
7. **No immortal ciphertexts.** Shared encrypted state must have a
   re-encryption / key-rotation path in the Phase 4 design, so data
   encrypted under a retired parameter set can be migrated. Long-lived
   secrets are not left sitting under yesterday's parameters.
8. **Standing watch.** The lattice-cryptanalysis frontier (this repo,
   estimator updates, dual-attack literature) is reviewed at every
   phase gate. A material change in the attack picture triggers a
   parameter review, recorded in this document's log below — not a
   quiet hope that nobody noticed.

## Review log

- 2026-12-02 — Document created (Kyle's order: "Protect Crypto").
  Source reviewed: anthropics/formal-math `lattices/` (four papers,
  Lean 4 formalization). Assessment: asymptotic results, no practical
  break of deployed parameter sets; protections 1–8 adopted as U5
  acceptance criteria.
- 2026-12-03 — Product-completion phase gate (see
  `docs/evidence/product-completion.md`). Commitments 1–4 and 8
  assessed MET for the finished prototype; commitments 5 (threshold
  decryption), 6 (≥256-bit commitments) and 7 (key-rotation path)
  recorded NOT implemented — stated limits of the prototype, and
  blockers for any future production claim. No material change in
  the attack picture since 2026-12-02.
- 2026-12-03 — Post-release audit remediation (Sol's independent
  audit: CONDITIONAL FAIL on wording/scope/hardening; all
  measurements and estimator results passed). Reassessments, recorded
  in full in `docs/evidence/product-completion.md` (remediation
  section) and `docs/evidence/audit-remediation.md`:
  (1) Commitment 1's MET label was premature — identity now covers
  set + ring degree + all cryptographic parameters, parameter
  objects are immutable through their public API, compatibility is
  enforced across RLWE/LWE/RGSW/PBS/bridge, and mixed-degree bridge
  jobs are refused as errors instead of panicking; MET now stands on
  that evidence, with the LWE layer's v1-modulus binding recorded as
  the scope limit. (4) Commitment 4 now has its written
  relative-noise assessment (`docs/evidence/u5.md` addendum):
  implemented sets at α ≈ 2^-28 with dual attacks priced in; the
  hypothetical two-limb α ≈ 2^-58 configuration (no encryption over
  Q implemented) carries an explicit justification burden before any
  use. (8) Standing-watch literature check performed: Chen's 2024
  quantum-LWE claim (ePrint 2024/555) withdrawn by the author after
  the Step 9 bug (found by Wu and, independently, Vidick) and still
  withdrawn; dual-attack cost models remain debated at the few-bit
  level in both directions (progressive-BKZ costing, BDGL overheads,
  MATZOV-line dual attacks); the pinned estimator (67e4e7d) remains
  the basis of the recorded numbers. No material change requiring a
  parameter action; no label in `u5.md` changes.
