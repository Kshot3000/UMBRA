# Quantum resistance — the evidence (2026-12-07)

**Claim, stated exactly:** UMBRA's encryption is lattice-based (RLWE),
the family NIST standardized for post-quantum cryptography. Priced with
the standard lattice estimator under **both** the classical and the
quantum cost models, UMBRA's two-limb RNS configuration at ring degree
N=4096 — the configuration the production parameter set (E1) is built
from — puts the cheapest known attack at **2^240.6 operations
(classical model)** and **2^222.1 operations (quantum model)**, far
above the 2^128 bar. The configurations that do *not* clear the bar are
listed just as plainly below; no configuration in this repo is called
production-secure until E1 promotes it with this evidence attached.

## Method

- Tool: malb/lattice-estimator @ `67e4e7d7f658b572128c22698a0fb6226e1e8358`,
  SageMath 10.7, run on alien (WSL) 2026-12-02/03.
- Instances: `LWE.Parameters(n, q, Xs=UniformMod(3), Xe=DiscreteGaussian(3.2))`
  for parameter sets v1 (q1 = 998,244,353), v2 (q2 = 897,581,057), and
  the combined two-limb modulus Q = q1·q2 ≈ 2^59.64, at N ∈ {1024, 2048, 4096}.
- Quantum cost model: BDGL16 with quantum sieve exponent 0.2570·β
  (classical run: 0.292·β); all other estimator logic unchanged. The
  quantum model prices a quantum attacker running the best known
  quantum-accelerated lattice sieves — it is the harsher model, and it
  is the one the headline numbers are quoted under.
- Raw output, verbatim: `docs/evidence/runs/u5-estimator.log` and
  `docs/evidence/runs/u5-estimator-quantum.log`.

## Results — cheapest known attack per configuration

| Configuration | Model | N=1024 | N=2048 | N=4096 |
|---|---|---|---|---|
| v1 (single limb) | classical | 2^114.2 | 2^235.3 | 2^504.8 |
| v1 (single limb) | quantum | 2^105.1 | 2^217.6 | 2^465.0 |
| v2 (single limb) | classical | 2^114.8 | 2^236.4 | 2^507.5 |
| v2 (single limb) | quantum | 2^105.7 | 2^218.8 | 2^467.2 |
| two-limb (RNS product) | classical | 2^58.2 | 2^113.8 | **2^240.6** |
| two-limb (RNS product) | quantum | 2^53.2 | 2^105.0 | **2^222.1** |

**What clears the 2^128 bar under both models:** the two-limb
configuration at N=4096, and both single-limb sets at N ≥ 2048.

**What does not — stated as plainly:** the two-limb configuration at
N=1024 and N=2048, and every set at N=1024. The parameter sets UMBRA
ships today run at the teaching sizes; they are labelled teaching-grade
on every surface, and this table is why the production direction starts
at two-limb N=4096 and nowhere else.

## Verify it yourself

```
python3 scripts/verify_quantum_resistance.py
```

The script parses the raw estimator logs, recomputes the cheapest
attack for all 18 instances, checks every number in the table above
against them, and asserts the threshold claims — including the
negative ones. It exits non-zero on any mismatch. (Run 2026-12-07 on
the coordinator's VM: PASS, all 18 numbers reproduced exactly.)

## Limits — what this does and does not prove

- An estimator **prices the best known attacks**; it is not a proof of
  security. A future cryptanalytic result can move these numbers — that
  is why `docs/LATTICE_THREAT_MODEL.md` re-reviews the frontier at
  every phase gate and why parameters sit behind crypto-agile traits.
- Shor's algorithm does not apply to lattice problems; Grover's is
  priced into the quantum cost model above and into the ≥256-bit hash
  commitments used across the bridge.
- The n=512 LWE layer used by the PBS path is **not estimated and
  carries no security label** (see `docs/evidence/u5.md`).
- Scope: this evidence covers the data UMBRA encrypts and computes on.
  It does not make Midnight's consensus or transaction signatures
  post-quantum — that is the chain's own protocol roadmap.

Credit: kshot
