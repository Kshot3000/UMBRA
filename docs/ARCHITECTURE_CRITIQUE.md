# UMBRA Architecture Critique & Refinement

A critique of the baseline blueprint, written against the Phase 1 code in
this repo. Where the blueprint is right, this says why; where it is
optimistic, this says what will actually bite, in roughly the order it
will bite.

**Status legend:** the Phase 1 CPU reference in `crates/umbra-core` is
real and tested. Everything GPU, PBS, threshold, and on-chain in this
document is design analysis, not shipped code.

---

## 1. The true bottleneck is PBS / blind rotation, not the NTT alone

The blueprint's kernel flow lists the NTT first, and NTT optimisation is
the most tractable work — but in TFHE-style programmable bootstrapping,
profiling consistently shows the cost dominated by the **external
product** (RLWE ⊡ RGSW) inside blind rotation: for each of the N
coefficients of the test polynomial, blind rotation performs a gadget
decomposition and a batch of polynomial products. The NTTs inside those
products matter, but:

- Gadget decomposition is memory-bound digit extraction, not transform
  work, and it does not fuse as nicely as a butterfly network.
- The bootstrapping key is huge (RGSW encryptions of every secret
  coefficient) and is re-read for every PBS. At realistic parameters it
  does not fit in L2; PBS is often a **VRAM-bandwidth problem wearing a
  compute costume**. Kernel design should start from "how many bytes of
  bootstrapping key move per PBS" not "how fast is my NTT".
- Consequence for Phase 2: benchmark PBS end-to-end first (HERMES-U2),
  and only then decide whether a custom fused NTT is even the right
  first kernel. It may be that a fused *decompose + NTT + pointwise*
  external-product kernel wins far more than a standalone NTT.

## 2. NTT on GPU: coalescing, twiddles, and bank conflicts

- **Memory coalescing.** A textbook iterative NTT has stride-doubling
  stages; the large-stride stages access global memory in a pattern that
  wastes most of each 128-byte transaction if done naively. The standard
  fixes are: keep a whole polynomial in shared memory / registers across
  *all* stages (only possible while N × limb-size fits), use a four-step
  / six-step (Bailey) decomposition for large N, and transpose between
  stage groups. For N ≤ 4096 with 32-bit limbs, one polynomial is
  4–16 KB — a single block can hold it, which is the easy regime. The
  hard regime is batch: thousands of polynomials for PBS, where the win
  is streaming, not per-polynomial heroics.
- **Twiddle factors.** Recomputing powers on the fly costs modular
  multiplies in the inner loop; precomputed tables cost memory traffic
  and can thrash shared memory. The usual compromise is precomputing
  per-stage roots and deriving within-stage twiddles by recurrence —
  accepting that the recurrence itself is a serial dependency per
  butterfly group.
- **Shared-memory bank conflicts.** Shared memory has 32 banks; an NTT
  stage whose stride is a multiple of the bank count makes every thread
  in a warp hit the same bank, serialising the stage. Padding or XOR
  swizzling of the shared-memory layout is not optional polish — at
  some strides it is the difference between full and 1/32 throughput.
- **Why fused NTT needs a different shape at N ≥ 4096.** The Phase 1 CPU
  code is radix-2 Cooley–Tukey (forward) / Gentleman–Sande (inverse).
  On GPU, radix-2 means log2(N) synchronised stages with poor arithmetic
  intensity per stage. Radix-4 / radix-8 butterflies and Stockham
  autosort formulations (which avoid the explicit bit-reversal pass and
  keep access patterns regular) become attractive as N grows, at the
  cost of more registers per thread. Any Phase 2 kernel proposal should
  state its radix, its synchronisation points, and where bit-reversal
  went — "fused NTT" without those three answers is a slogan.
- **The twist is not free.** Our negacyclic NTT scales every coefficient
  by ψ^i before and ψ^-i after. On CPU that's noise; on GPU it is two
  extra passes over the data unless fused into the first/last butterfly
  stage. Fuse it.

## 3. RNS limb sizing

Real FHE moduli are 100+ bits; no single word holds them, so ciphertexts
are stored as several residues modulo smaller primes (RNS limbs).

- **~30-bit limbs** (like this repo's q = 998244353) keep products of two
  residues inside 64 bits with headroom for lazy reduction, map cleanly
  onto the 32-bit integer pipelines GPUs actually have, and each limb
  can be an NTT prime of the form c·2^k + 1. This is the mainstream
  choice (and why Phase 1 deliberately uses one such prime as its whole
  modulus: Phase 3 adds limbs, it does not redesign).
- **~50–60-bit limbs** halve the limb count but force 128-bit emulation
  on GPU integer units that are natively 32-bit; the multiply throughput
  loss usually eats the savings. 64-bit limbs are a CPU habit.
- **Limb count is a noise decision.** Every limb added raises the total
  modulus Q, which raises the noise budget — and lowers security at
  fixed N, per the lattice estimator. "Add a limb" is never a free
  performance move; parameter sets must be quoted as (N, log Q, σ) and
  run through an estimator before anyone says the word "secure". This
  repo claims no security level for exactly this reason.
- Each limb multiplies PBS key size and external-product work linearly.
  RNS sizing is therefore also a VRAM decision (§1).

## 4. Threshold decryption is the sharpest security edge

Shared encrypted state is the whole point of UMBRA — and the moment
more than one party must cooperate to decrypt, three problems appear:

- **Smudging / noise flooding.** A partial decryption share is
  (roughly) a masked inner product with a secret share. Without adding
  large flooding noise to each share, the share leaks information about
  the secret through the very noise term Phase 1 so carefully measures.
  Flooding noise must be exponentially larger than the ciphertext noise,
  which forces larger moduli — which feeds straight back into §3.
- **No single node may ever hold a whole key.** If one GPU worker can
  decrypt, UMBRA is a trusted server with extra steps. Key generation
  itself must be distributed (DKG) or the "shared key" was born
  compromised on whoever generated it. Phase 1's `keygen` is a single
  secret by design — fine for a reference, disqualifying for a network.
- **Bootstrapping keys leak structure.** Whoever holds the PBS key can
  evaluate functions but the key is an encryption of the secret under
  itself (circular security assumption). That assumption is standard in
  TFHE and must be *stated*, not discovered later. Key-switching keys
  have the same flavour. Any UMBRA security write-up that omits the
  circular-security assumption is incomplete.
- **Malicious vs honest-but-curious workers.** Threshold decryption
  protocols usually assume a threshold of honest parties. A decentralised
  GPU network does not get that assumption for free; §5 is the other
  half of this problem.

## 5. Verifiable execution

Proving FHE execution adds a distinct cost for tracing and verifying
bootstrapping. HasteBoots demonstrated batch proofs for 16 TFHE operations
in under a minute in its published experiment. Its artifact implements
its own traced bootstrapping with explicit parameter sets. UMBRA's
TFHE-rs CUDA path and Midnight verification each need a compatibility
and cost study before this becomes a release plan.
[USENIX paper](https://www.usenix.org/conference/usenixsecurity26/presentation/liu-fengrun)
and [HasteBoots artifact](https://github.com/f7ed/HasteBoots).

The bridge can use these levels of evidence:

1. **Attestation + commitment binding (v1).** The worker posts the
   output ciphertext commitment and signs (job id, input commitments,
   output commitment, backend/parameter-set id). A valid signature
   authenticates the worker's claim. `SettleResponse` currently models
   the commitment and an unverified attestation field.
2. **Spot-check / optimistic re-execution (v1.5).** A fraction of jobs
   are deterministically re-executed by an independent worker (or
   challenged after the fact, fraud-proof style, with the job's inputs
   committed in advance). Byte-for-byte output checks require a pinned
   implementation with measured reproducibility across the eligible
   workers. Alternate ciphertext encodings of the same plaintext result
   require a verification relation that checks equivalence.
   `docs/COURT.md` is a prototype of the challenge, settled on Cardano.
3. **ZK proofs at the edges (already Midnight's job).** Input validity
   ("this ciphertext encrypts a bid in range") and selective disclosure
   need explicit circuits. An input-validity proof must bind the amount
   and slot encoded in the ciphertext to the admitted job's input commitment.

Nockchain's AI-PoW verifier supplies setup and reconstructs the expected
statement independently of the worker. Apply that boundary to UMBRA by
binding each result to the network, contract, job revision, operation,
parameter set, evaluation key, and ordered input commitments. A future
proof verifier would use that job definition to select the accepted
verification relation.
[Nockchain verifier design](https://github.com/nockchain/nockchain/blob/ed1edfcc988d1a6846e4dfdb10eff0fd05295ff4/crates/lib/ai-pow-zk/README.md#maintained-invariants).

## 6. Crypto-agility: necessary, and easy to do badly

- Traits (`LatticeParams`, `NttBackend`, `CiphertextPacker` in
  `umbra-core`) separate *what* from *how*, which is the easy half.
- The hard half is **versioning**: a ciphertext is meaningless without
  its exact parameter set, encoding, and key id. Every serialised
  ciphertext and every on-chain commitment must carry a parameter-set
  identifier, or a "hot swap" of parameters silently corrupts every
  in-flight job. Treat parameter sets as immutable, content-addressed
  objects; never mutate one in place.
- Agility also multiplies the test matrix: every backend must pass the
  same known-answer tests against the naive reference (the pattern in
  `umbra-core`'s NTT tests), or "agile" becomes "each backend is wrong
  in its own way".
- Finally: agility is not a security property. A negotiation mechanism
  that lets a job *downgrade* to weaker parameters is a vulnerability
  with good branding. Parameter choice belongs to the application /
  contract, not the worker.

## 7. Midnight-specific gaps

- **Compact has no FHE types — and that's fine.** A length-4096 RLWE
  ciphertext with several RNS limbs is hundreds of KB. Nothing like
  that belongs on-chain. The blueprint's hash-only commitment design
  is correct: Compact stores commitments and disclosure proofs;
  ciphertexts live off-chain; the indexer/DUST implications are that
  job metadata (timing, sizes, participant linkage) still leaks through
  the on-chain footprint even though contents don't — metadata privacy
  is a separate, unsolved-here problem.
- **Midnight's ZK and UMBRA's FHE compose, they don't merge.** Compact
  circuits prove statements about private state; they cannot reach
  inside an RLWE ciphertext. Bridges between a ZK statement and an FHE
  ciphertext ("this ciphertext encrypts the same value I just proved
  something about") require dedicated proof machinery (verifiable
  encryption). Phase 4 must scope this honestly: the first demo should
  use statements that don't need that bridge, or build the bridge as
  its own explicit, reviewed component.
- **Fees / DUST.** GPU jobs are expensive off-chain work triggered by
  on-chain events. Who pays the worker, in what, and what stops job
  spam, is an economics design the blueprint doesn't cover; a coprocessor
  network without it is a free GPU for whoever scripts it first.
- **Finality and latency.** PBS-heavy jobs take seconds-to-minutes.
  Contract design must be asynchronous (commit → pending → settle)
  rather than pretending compute happens inside a transaction.

## 8. Phase 4 demo choice: Silent Gavel

The right first end-to-end demo is a **sealed-bid auction**, because
Kyle's Midnight Dapps work already has one live on Midnight Preview:
**Silent Gavel** — two sealed bids were committed, revealed after the
deadline, and finalised at a clearing price, verified via the hosted
indexer. UMBRA's Phase 4 version asks the harder question Silent Gavel
currently answers with commit/reveal: *can the tally be computed
without anyone revealing their bid at all?*

Scoping honesty for that demo:

- The Phase 1 encoding (one bit per coefficient, (Z/2)^N plaintexts)
  computes XORs, not integer comparisons — and "highest bid wins" is a
  comparison. Phase 4 needs either an integer/bitwise TFHE-style
  encoding with PBS per gate, or a restricted auction form (e.g.
  encrypted tally of fixed-denomination bids) whose operations are
  additions only. Pick the restricted form first; it is achievable,
  demonstrable, and doesn't smuggle in a comparison circuit nobody
  built.
- The `umbra-node` demo uses Silent Gavel's live-run bid values (76
  and 92) and prints their XOR labelled as exactly that — a wiring
  demo, not an auction result.

## 9. Smaller, real issues in the Phase 1 reference itself

- The deterministic PRNG is not a CSPRNG (see `rng.rs`) — fine for
  tests, fatal for keys. The sampler interface is the fix point.
- Box-Muller Gaussian sampling is not constant-time and its float
  tails are not what a production sampler should ship; CDT / Knuth-Yao
  is the production answer.
- A single ~30-bit modulus at N=1024 with σ=3.2 is a teaching parameter
  set. No lattice-estimator run backs a security claim, and none is
  made.
- Fresh-ciphertext noise in this scheme is just the encryption error
  `e` (the `a·s` term cancels in decryption); the interesting noise
  story starts with operations — which is why the tests measure noise
  *after* addition and scalar multiplication, not just at encryption.
