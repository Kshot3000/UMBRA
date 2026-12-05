# Sol — parameter direction, Preview trust, and expiry design

2026-12-03. **Design proposal and evidence review only; not implemented,
not a new security claim, not authorization to deploy or publish.**
Source tree reviewed: main `73e0a49e65ecd97593c257a64e3a2906e8303ccb`.
The original brief predated the live Preview deployment, the two complete
estimator logs, and issue #19's dual-card run. Those records supersede its
placeholders.

## 1. Parameter verdict and next gate

I extracted the minimum rop exponent in each instance from
`docs/evidence/runs/u5-estimator.log` and
`docs/evidence/runs/u5-estimator-quantum.log`. Tool and input pin:
`67e4e7d7f658b572128c22698a0fb6226e1e8358`, SageMath 10.7, per
`docs/evidence/u5.md`. The table is model output, not measured attacks.

| Ring config | N | Classical log2(rop), cheapest | Quantum log2(rop), cheapest | Clears modelled 128 target in both? |
|---|---:|---|---|---|
| v1 | 1024 | 114.2 bdd | 105.1 bdd | no |
| v1 | 2048 | 235.3 dual_hybrid | 217.6 dual_hybrid | yes |
| v1 | 4096 | 504.8 dual_hybrid | 465.0 dual_hybrid | yes |
| v2 | 1024 | 114.8 bdd | 105.7 bdd | no |
| v2 | 2048 | 236.4 dual_hybrid | 218.8 dual_hybrid | yes |
| v2 | 4096 | 507.5 dual_hybrid | 467.2 bdd | yes |
| two-limb (model only) | 1024 | 58.2 bdd | 53.2 bdd | no |
| two-limb (model only) | 2048 | 113.8 bdd | 105.0 bdd | no |
| two-limb (model only) | 4096 | 240.6 dual_hybrid | 222.1 dual_hybrid | yes |

**Every row is teaching-grade.** The two-limb model clears both only at
4096; that is not an assertion that it is the only row anywhere above
128. The current RNS implementation is representation/multiplication,
not encryption at the combined modulus. The actual PBS input LWE at
n=512 and its extracted LWE at n=1024 in v1 are separate, not estimated
by these ring rows. The deterministic non-CSPRNG and rounded
floating-point Box-Muller sampler in `crates/umbra-core/src/rng.rs`
do not implement the cryptographic distribution assumed by a
production security argument. Uniform ternary and ideal discrete
Gaussian width 3.2 are sensible *idealized* inputs for the teaching
ring-layer sensitivity sweep, but the LWE estimator does not analyze
all structured RLWE, circular/key-dependent evaluation-key samples,
implementation attacks, or compositional security. Do not call it a
proof or an end-to-end lower bound.

For the next run explicitly record n, q or Q, secret and error
distributions (including exact sampler convention), sample budget m
(unlimited and actual accessible counts), all attack families with
both model parameters, time/memory assumptions, tool pin, evaluator
key sample structure and any modulus/encoding changes. Estimate
n=512, every extraction/switch dimension, the actual ring degree,
and each encryption/evaluation-key parameter regime. Compare modeled
noise with the implemented sampler distribution. Standard independent
LWE estimates are a screening model, not a reduction ruling out all
ring-specific or correlated-sample attacks. References:
https://lattice-estimator.readthedocs.io/en/latest/_apidoc/estimator.lwe_parameters/estimator.lwe_parameters.LWEParameters.html
and the exact pinned run in U5.

### Ranked direction

1. **Increase dimension first** for the weak layer(s), within supported
   N=1024/2048/4096 for the ring. Use N=4096 as research baseline if a
   two-limb *encryption* prototype is needed. If it is not, prefer the
   smallest audited single-limb dimension with measured correctness
   and agreed headroom. Ring dimension does not fix n=512 LWE; a larger
   LWE dimension and evaluation-key redesign are the constraint that
   must move if that layer fails. Benchmark key footprint and transfers
   again; preserve compatibility/error gates.
2. **Increase sigma only after the correctness/noise model.** For
   fixed q increasing noise can improve lattice resistance, but it
   consumes correctness margin. U4's observed 200-trial switched
   median was 43682 (0.0175% of q/4), max 192660. Separate four full PBS
   examples had final noise up to 1.6666% of q/4; the small switched
   median is neither a tail bound nor the full PBS margin. Before
   changing sigma or claiming a failure probability, derive a bound
   over the complete depth/workload, then test full-chain tails,
   key sizes, and correctness with independent random seeds.
3. **Tune PBS gadget base/levels to buy back noise margin**, not as a
   direct hardness label. Start with current B=2^10, l=3 for the
   single-limb q; choose l so all coefficients are exactly represented
   for the new modulus, including sign convention. U4's B=2^15,l=2
   noisier alternative is a pre-code prediction, not a measured win.
   A 60-bit Q cannot use the same three 10-bit digits without an
   explicitly justified decomposition scheme. Compare correctness,
   resident memory/traffic and full-chain latency.
4. **Add RNS limbs last, for necessary arithmetic depth/range only.**
   At fixed N and absolute sigma, raising Q shrinks relative noise
   and weakens the estimator results (the current table demonstrates
   the effect). Re-estimate and re-prove CRT, decomposition, noise,
   sampler and parameter-id gates before changing limb count.

Proposed research gate (not an adopted U5 target): an explicit
128-bit target with at least 32 modeled bits of headroom in every
actual layer under the minimum of classical and quantum cost models,
plus independent cryptanalysis/sampler review, a bounded failure
budget and negative tests. The ring-only numbers show that candidate
directions exist inside supported N; they do not establish that the
full PBS path meets the target within current constraints. If the LWE
or evaluation-key layer cannot meet the margin at an acceptable
correctness cost, move that layer's dimension, not the public label.
Commitments 5–7 remain NOT implemented.

## 2. U6: what the chain verifies versus what it trusts

The actual Preview contract
`e500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291`
deployed at block 380588 and settled at block 380617, five contributions
totaling 397. Sources: `docs/evidence/u6-preview.md` and
`docs/evidence/u6-preview-verification.md` (runner/indexer and
independent check). The historical manifest uses its original
`params_id=0x5a192a64c91b4e07` and the CPU reference path. Do not
retroactively substitute the proposed remediation ID or call it GPU
execution.

Read `contracts/umbra-tally.compact`: the contract checks nonduplicate
opaque digests, consistent caller-supplied ring/parameter metadata per
job, at least one input, and no repeat settlement. It stores an output
digest and attestation digest; it does not recompute the FHE sum,
check a ciphertext opening, link an ordered job-specific list of all
input digests to settlement, authorize a worker/settler, require an
availability window, or prove decryption. Commitments are held in a
global set, not an indexed manifest per job. Any admitted caller can
try to commit/settle under the current entry-point rules. A transaction
proof that the Compact state transition was valid is not a proof of
FHE evaluation. The runner hashes the serialized ciphertexts with
SHA-256 for Preview, while the bridge still uses a 64-bit placeholder
internally and the contract accepts caller supplied 32-byte values.
Consequently commitment 6 is still NOT implemented end-to-end.

### Proposed canonical v2 job protocol

* Define a versioned canonical byte format with fixed unsigned
  little-endian integer widths, explicit bounded lengths for variable
  data, ordered RNS limbs, canonical residues below modulus, exact N,
  and reject unknown encodings, trailing bytes and mismatched lengths.
* `paramsDigest = H(domain "UMBRA/params/v2", canonical parameter
  record)` commits to scheme, encoding, degree, ordered primes,
  roots, sigma/sampler identifier, LWE dims, gadget bases/levels,
  key epoch and protocol version. The current 64-bit params_id
  may survive as a UI index, never the binding identity.
* Define jobId from version, network/contract, job type, nonce and
  authorized submitter. Domain-separate input, output, manifest, and
  attestation hashes. For each indexed input hash the jobId, index,
  parameter digest, epoch/key identifier, ciphertext shape and full
  canonical ciphertext bytes. No hash of a small plaintext bid alone.
* Bind the final input count and ordered manifest root to the job;
  reject duplicate index, repeated commit, wrong params, or wrong
  epoch. Close registration before any worker accepts the job.
  Result hash includes jobId, frozen input root, operation and
  canonical result ciphertext. Signed worker attestation includes
  the same values, worker identity/key, code artifact hash,
  backend identifier and time/epoch. Signature authenticates the
  statement; it does not make it true.
* SHA-256 is a practical compatibility step for current 32-byte
  Preview digests. A 256-bit hash has 128-bit *classical collision*
  strength and 256-bit classical preimage strength; the Grover-style
  preimage argument alone does not establish 128-bit quantum
  collision resistance. Evaluate a versioned 384-bit digest
  (e.g. SHA-384 or SHA3-384) if collision binding must carry that
  conservative quantum margin; this requires a contract/format
  change rather than truncation. Reference:
  https://csrc.nist.gov/Projects/Hash-Functions
  and https://doi.org/10.6028/NIST.IR.8547. No hash construction
  by itself proves FHE computation, plaintext validity, or secrecy.

### Proposed settlement/challenge state machine

OPEN -> FROZEN -> PROPOSED -> FINAL or DISPUTED -> REJECTED/RETRY.
This is a design, not present code.

Authorized participants commit encrypted inputs with validity and
range constraints (for real bids: prove well-formed encrypted
contribution, job key, allowed amount, identity/eligibility and
aggregate range without posting bid). A registered worker proposes
the output digest and signed attestation. During a proposed
24-hour Preview challenge window (policy choice, not observed
network behavior), any eligible independent verifier can fetch the
frozen manifest and ciphertexts and recompute hashes and exact
coefficient-wise sum modulo each limb. No decryption key is needed
to detect a wrong ciphertext sum. Verify the prescribed ciphertext
encoding; correct ciphertext arithmetic alone does not prove
inputs satisfy valid plaintext ranges. If the result is missing,
the proposal fails closed. Enforce time/height via a supported
verified chain mechanism, not an untrusted client clock; measure
challenge operations and define a bounded timeout before deployment.

A dispute mechanism needs enforceable evidence verification:
either a Compact-verifiable computation proof over bound input and
output hashes (including validity/settlement claims as applicable),
or an explicitly trusted independent adjudicator/quorum until that
exists. Posting an alleged mismatching digest alone cannot resolve
a dispute. No finalization when an unresolved challenge or data
unavailability exists. Resist worker/submitter censorship and
sybil disputes; design bonds only after Preview threat tests,
not as a feature we claim today.

### Independent reproduction and privacy

For the synthetic demo, publish the exact source and toolchain
pins, reference command, public fixed demo seed, known five
contributions, canonical byte manifest and expected hashes,
network/address/observed transaction identifiers and block heights,
and backend selection. The seed is a public *fixture*, and the
five values are intentionally public, not a claim of bid privacy.
The live runner's deployment wallet seed must never be shared.

For privately submitted future jobs publish canonical encrypted
inputs to authorized availability peers, a public job manifest root,
public/evaluation-key material needed to recompute, algorithm,
parameter digest, encoding and binary/source hashes. Independent
peers reproduce the output ciphertext and commitment without
private keys or revealing bids; verify the aggregate via a
threshold-decryption transcript with a proof of correct shares or
other verifiable decryption. Do not publish real encryption
randomness, secret shares, wallet seed or private bids. Reproduction
of a real job means the same committed ciphertexts and deterministic
evaluation (or explicitly specified verified randomness), not
regenerating secret encryption randomness from a public seed.

## 3. Expiry: reconcile commitment 7 with immutable ledgers

Keep ciphertext bodies off-chain; public chain stores domain-separated
commitments and minimal metadata. Encrypt transport/storage with
separate keys, distribute ciphertexts to a defined minimum number of
independent availability holders during the challenge window, and
require access/availability checks before a worker can settle. A
missing input means job failure, not silent omission. Retention
policy: keep the exact encrypted manifest through settlement plus
the challenge/recovery interval; then delete eligible copies,
including caches and backups under controlled operators. Expose
availability and expiry policy as explicit metadata.

Key epochs are necessary for forward migration; independently
reviewed threshold keys and re-encryption/key-switch procedures
must migrate live state before retirement, test the migration
and prevent future jobs under the retired epoch. Key erasure under
honest holders is useful against later key compromise; a deletion
attestation does not prove that an adversary or backup never
retained old ciphertext or key material. Cryptanalysis can attack
captured historical ciphertexts directly even if keys are erased.
Do not claim erasure from a public chain or that re-encryption
retroactively protects a recorded ciphertext. No confidentiality
horizon can be inferred as a guaranteed number of years from rop.

Proposed commitment 7 text:
> Shared encrypted state is versioned by key and parameter epoch.
> Long-lived sensitive ciphertext bodies are not published to
> immutable public ledgers. Before an epoch is retired, live state
> must migrate through a checked re-encryption/rotation protocol.
> Controlled holders apply an explicit availability and retention
> policy, delete eligible data and keys after expiry, and record
> the review and residual exposure. Public commitments and copies
> obtained by others may be permanent. Rotation and deletion do
> not retroactively secure historical ciphertexts against future
> cryptanalysis. No lifetime or erasure guarantee is claimed.

This is a proposed replacement, not a change to the binding threat
model; the maintainer and independent verifier must approve the policy/design before a new phase
gate. Threshold decryption also is not by itself a defense against
a direct lattice break of captured ciphertexts; phrase commitment 5
as defense against custody compromise, with separate confidentiality
assumptions. Commitments 5, 6 and 7 all remain NOT implemented.

## 4. Release audit and ordering

The independent release audit was CONDITIONAL FAIL. Sol's exact
e8d60f0 re-check is posted on PR #33:
https://github.com/Kshot3000/UMBRA/pull/33#issuecomment-7394985587
Remaining identity/shape gates and scope/currency issues block its
merge; no public release assurance follows from this design note.
Do not merge or call the console verified until the exact final
trees receive the designated independent verdicts.

Issue #19 is now closed: PR #34 and `docs/evidence/dual-gpu.md` record
the dual-card Silent Gavel protocol against the raw JSONL and file
the historical 2.41M combined batch NTT raw logs. This is no longer
an unrun queue item. Separate summed per-card rates from a measured
joint wall-clock throughput, keep GPU 0 fade and full repetition
range visible, and do not conflate the NTT and auction workloads.
Any undocumented dual-card N=4096 public claim remains barred.
Priority is the residual release-remediation gates, then a thorough
controlled thermal/power follow-up if hardware permits, then the
new cryptographic protocol/parameter work. This proposal does not
change README/site claims or the independently verified historical
Preview record.
