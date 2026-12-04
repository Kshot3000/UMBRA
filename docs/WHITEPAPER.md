# UMBRA — A GPU-Accelerated Fully Homomorphic Encryption Coprocessor for Midnight

**White Paper — Version 1.0 — December 3, 2026**
**Author: kshot ([@kshot9000](https://x.com/kshot9000))**
**Code: https://github.com/Kshot3000/UMBRA · Site: https://kshot3000.github.io/UMBRA/**

![UMBRA — GPU-Accelerated Fully Homomorphic Encryption for Midnight](assets/whitepaper-card-1.webp)

![Live on Midnight Preview — encrypted tally settled on-chain, verified result 397](assets/whitepaper-card-2.webp)

---

## Abstract

UMBRA is a fully homomorphic encryption (FHE) engine built to serve as a
confidential-compute coprocessor for the Midnight network. Midnight already
gives users selective disclosure through zero-knowledge proofs; UMBRA adds the
complementary capability — computing *over* data that no party, including the
computer doing the work, ever sees in plaintext. Encrypted inputs are
committed on-chain, the computation runs on ciphertexts on commodity NVIDIA
GPUs, and the settled result is posted back to the chain where anyone can
verify the job's inputs and outputs in the public indexer.

UMBRA is released and live on Midnight Preview today. Its first end-to-end
job — an encrypted tally — was deployed, computed, settled, and independently
verified on-chain, decrypting to exactly its expected result. This paper
describes the design, the measured performance, the security model as it
stands (including what is *not* yet implemented, stated plainly), and the
roadmap from the working demonstration to a standing multi-node coprocessor
service.

## 1. The problem: proofs hide inputs, but somebody still holds them

Zero-knowledge proving, Midnight's native tool, proves a statement is true
without revealing the inputs — but the prover must hold the plaintext to
produce the proof. Many real workloads have no party who should hold the
plaintext at all:

- A sealed-bid auction where no auctioneer may see the bids.
- A vote tally where no counter may see individual ballots.
- A risk or credit computation over records no processor may read.

FHE closes that gap. Data is encrypted under a key the compute node never
possesses; the node evaluates the circuit directly on ciphertexts; only the
key holder can decrypt the result. UMBRA's role in the Midnight stack is to
make that computation fast enough (GPU acceleration), accountable enough
(on-chain job commitments), and honest enough (published evidence and stated
limits) to be worth building on.

## 2. Design

### 2.1 Cryptographic core — RLWE

UMBRA is built on Ring Learning With Errors (RLWE). Ciphertexts are pairs of
polynomials in the ring `R_q = Z_q[x] / (x^N + 1)`. Encryption adds a small
error term drawn from a narrow distribution; that error is what makes the
scheme hard to break, and managing it is the central engineering problem of
any FHE system:

- **Homomorphic addition** is coefficient-wise and cheap.
- **Multiplication** is polynomial multiplication modulo `x^N + 1`, performed
  with the Number Theoretic Transform (NTT) — the modular-arithmetic analogue
  of the FFT — and followed by relinearisation (key switching) to keep
  ciphertext size constant.
- **Noise growth** is tracked through every operation. When the noise budget
  approaches exhaustion, **bootstrapping** — in UMBRA's case a programmable
  bootstrapping (PBS) step that evaluates a lookup table while refreshing the
  ciphertext — resets the noise and simultaneously computes a non-linear
  function for free.

### 2.2 Identity binding

Every parameter set carries a cryptographic identity (`params_id`, an
FNV-1a stamp over the full parameter tuple), and keys and ciphertexts are
stamped with the identity of the parameters that produced them. Operations
check identity before they run: a ciphertext extracted under one parameter
set cannot be silently key-switched or bootstrapped under another, and GPU
resident-key handles bind the full identity (dimension, modulus, parameter
stamp) at creation and reject mismatches *before* any device call. These
checks exist because a shape-compatible but identity-wrong ciphertext is
exactly the class of bug that corrupts results silently — UMBRA's defect
programme (Section 6) treats it as a safety property, not a style rule.

### 2.3 GPU acceleration

The hot paths — NTT butterflies, key switching, and the batched external
product at the heart of PBS — are implemented in CUDA and run on consumer
NVIDIA GPUs (developed and measured on RTX 3090s). A resident evaluation-key
API keeps key material on-device across operations so end-to-end bootstrap
latency is measured with the keys where the compute is, not shuttled per
call.

### 2.4 The Midnight bridge — commit → compute → settle

On-chain, UMBRA jobs are coordinated by a Compact contract acting as a job
board. Only hashes ever touch the chain:

1. **Commit** — each input is hashed (SHA-256) and the digest committed to
   the contract.
2. **Compute** — the worker fetches the ciphertexts off-chain, evaluates the
   circuit under FHE, and produces the encrypted result.
3. **Settle** — the output commitment is posted to the contract. Anyone can
   re-check the input digests and the settled output in the Midnight indexer;
   only the key holder can decrypt the result.

The chain therefore gets a public, auditable record of *which* job ran over
*which* committed inputs — and learns nothing about the data itself.

## 3. Live deployment — Midnight Preview

UMBRA's tally workload is deployed and settled on Midnight Preview:

| Item | Value |
|---|---|
| Contract | `e500cb4ddd09a40711e1418af94452ef16d63a949a749727dc885deb12aed291` |
| Job | `umbra-live-preview-tally-1` |
| Deploy | block 380588 |
| Input commits | 5 inputs, blocks 380595–380613, all five SHA-256 digests present on-chain |
| Settle | block 380617 |
| Result | settled output decrypts to exactly **397** |

The deployment was verified twice by independent paths: once by the
deployment runner, and once independently by a second seat reading the chain
through the indexer and confirming the input count, every digest, and the
decrypted result (recorded in the repository as PR #40).

## 4. Measured performance

All figures below were measured on RTX 3090 hardware and are recorded with
their raw evidence in `docs/evidence/` in the repository. Estimates are
labelled as such and are never blended with measurements.

| Measurement | Result |
|---|---|
| Batched NTT throughput, N=4096, single card | ~491,513 products/s (≈252× the CPU path) |
| Batched NTT throughput, N=1024, dual card | 2,410,901 products/s |
| End-to-end GPU PBS (own implementation) | 328.2 ms vs ~1.4 s CPU (≈4.3×) |
| Silent Gavel workload, single card | 19.4× vs its baseline |

## 5. Post-quantum posture

RLWE belongs to the lattice family — the same family NIST selected for the
post-quantum standards (ML-KEM, ML-DSA) — because no known quantum algorithm
solves lattice problems efficiently: Shor's algorithm does not apply, and
Grover's algorithm yields only a quadratic speedup that parameter margin
absorbs. UMBRA's parameter programme is costed under both classical and
quantum lattice-estimator models; under both models, the current two-limb
construction clears a 128-bit security target only at N=4096. The estimator
programme that promotes a parameter set from teaching-grade to
production-labelled is stage E1 of the roadmap, and until that evidence
exists every UMBRA surface labels the current parameters teaching-grade.

## 6. Security model — status, stated plainly

UMBRA's threat model (`docs/LATTICE_THREAT_MODEL.md`) scores itself against
eight commitments. As of the release gate (December 3, 2026):

- **Met:** parameter identity and estimator accounting (commitments 1–4) and
  the release-gate evidence discipline (commitment 8).
- **Not implemented, and recorded as such:** distributed key generation,
  smudging noise on partial decryptions, and ciphertext expiry / key
  rotation (commitments 5–7). Today, decryption is single-key-holder. These
  are stage E3 of the roadmap; no UMBRA surface claims otherwise.

Alongside the threat model, UMBRA runs a standing defect-class programme:
when a validation gap is found (an unvalidated modulus, an unchecked noise
parameter, a residue returned out of range), the fix is required to close
the defect *class* — every entry point, every copy — with negative tests
that prove the bad input is now rejected, before the change merges.

## 7. Limitations

- Current parameters are **teaching-grade** (see Section 5). The engine is
  correct and measured; the production parameter set is roadmap stage E1.
- Decryption is **single-key-holder** until threshold decryption (E3) lands.
- The on-chain bridge today runs the tally workload; the general job
  pipeline is roadmap stage E2.
- Performance figures are RTX 3090 measurements; other hardware will differ.

## 8. Roadmap — from demonstration to standing service

- **E1 — Production parameter set.** Execute the estimator programme
  (classical + quantum cost models, margin recorded) and promote a parameter
  set to an estimator-backed label, shipped with its evidence.
- **E2 — General job pipeline.** Jobs become (circuit descriptor, input
  commitments, output commitment); the sealed-bid auction with full PBS runs
  end-to-end on Preview as the proof workload, indexer-verified like the
  tally.
- **E3 — Threshold decryption.** Distributed key generation (no single node
  ever holds a whole key), smudging noise on partial decryptions, and
  ciphertext expiry / rotation — implementing threat-model commitments 5–7.
- **E4 — Multi-node operation.** At least two independent nodes execute
  commit → compute → settle across nodes on Preview, exercising the worker
  protocol (job claim, attestation, spot-checks).
- **E5 — Mainnet-readiness gate.** Every commitment re-scored against live
  evidence, remaining gaps stated as limits, and the deployment decision
  packaged for review. Mainnet deployment itself is a separate, deliberate
  decision — it is not part of this roadmap's automatic path.

## 9. Links

- **Code:** https://github.com/Kshot3000/UMBRA
- **Site & lab:** https://kshot3000.github.io/UMBRA/
- **Threat model:** https://github.com/Kshot3000/UMBRA/blob/main/docs/LATTICE_THREAT_MODEL.md
- **Evidence index:** https://github.com/Kshot3000/UMBRA/tree/main/docs/evidence
- **Author:** [@kshot9000](https://x.com/kshot9000)

---

*UMBRA is independent work by kshot, built in the open. Every performance
figure in this paper traces to a measured run recorded in the repository;
every limitation is stated where a reader would look for the claim.*
