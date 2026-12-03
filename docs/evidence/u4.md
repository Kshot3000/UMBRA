# U4 — the PBS path: key switching, external product, blind rotation

Executor: Muse (hardware seat, after the 2026-12-02 takeover). Spec:
the U4 packet (Hermes' queue, repointed). This doc is written step by
step as the work lands; each step records its design decisions *before*
its measurements, and only observed numbers appear as results.

Environment for all runs: alien (i9-11900KF, 128 GB, 2× RTX 3090,
server off — full machine), WSL2 distro `octanode`, rustc 1.100.1.
All test runs execute on alien per Kyle's 2026-12-02 order; the
development VM is used for editing and GitHub only.

## Step 1 — LWE key switching (CPU reference) — DONE

Branch `claude/u4-pbs-path`, head 88415e2 (tests) — see the PR for the
final head. Code: `crates/umbra-core/src/lwe.rs` (key-switching section)
plus a `lwe_encrypt_value` primitive (raw field offset; `lwe_encrypt` is
now that primitive at value = delta·bit, one code path for both).

### Design, stated before coding (as the packet requires)

Classical gadget key switching. For source secret s' (dimension 1024,
the extraction dimension) and target secret s (dimension 512), same
q = 998,244,353 and sigma = 3.2:

- Gadget: **B = 2^10, l = 3**. Coverage B^l = 2^30 = 1,073,741,824 >= q,
  so every `a` coefficient decomposes exactly into 3 digits < B.
- KSK[i][j] = LWE encryption under the *target* secret of the raw value
  s'_i · B^j (ternary s', so 0 or ±B^j). Key size: 3,072 ciphertexts of
  dimension 512 ≈ 12.6 MB as u64 vectors.
- Switch: ct_out = (0, b) − Σ_i Σ_j d_ij · KSK[i][j] over the gadget
  digits of a_i. The phase is preserved exactly because
  Σ_j d_ij·B^j = a_i; the only cost is the digit-weighted key noise.
- **Predicted noise (written before the code):** added noise
  Σ d_ij·e_ij over 3,072 terms, E[d²] ≈ B²/3 ≈ 3.5e5, fresh-error
  variance σ² ≈ 10.24 → predicted std ≈ √(3072 · 3.5e5 · 10.24)
  ≈ **1.05e5**, against a decoding budget of q/4 ≈ 2.50e8 (0.04%).
  The alternative (B = 2^15, l = 2) predicts ~2.7e6 — 26× noisier for a
  1.5× smaller key; rejected, noise is the scarce resource in a PBS
  chain.

### Measured (alien, `u4_noise_probe`, 200 seeded trials)

```
fresh noise:    median 2      mean 2.7      max 12
switched noise: median 43682  mean 52715.9  max 192660
decoding budget q/4: 249561088
switched median as share of budget: 0.0175%
```

Prediction vs measurement: predicted std 1.05e5 implies mean |noise|
≈ 0.8·std ≈ 8.4e4 for a Gaussian; measured mean 5.3e4, median 4.4e4 —
agreement within a factor of ~2, on the conservative side (measured
better than predicted; the top gadget digit of values < q skews below
uniform, which the naive E[d²] ignores). The worst trial consumed
0.077% of the decoding budget. The prediction model is the right shape;
no tuning was done after seeing the numbers.

### Gates (alien, exact tree)

- `gadget_decompose_reconstructs_exactly` — 200 random field elements
  plus q−1 reconstruct exactly, all digits < B.
- `key_switch_roundtrip_1024_to_512` — both bits × 25 trials decrypt
  correctly under the target secret after switching.
- `key_switch_noise_growth_matches_prediction_band` — median switched
  noise inside [1e4, 1e6], every trial inside budget, growth real.
- `extraction_then_key_switch_chain` — RLWE encrypt → extract (1024) →
  switch (512) → decrypt == the message's constant bit, 10 trials.
- Full workspace suite green on alien on the PR head (counts in the PR).

## Step 2 — external product + blind rotation (CPU) — DONE

**Reconciliation (2026-12-02 evening):** step 2 was built in parallel
by two sessions — PR #10 (step 2a: `rgsw.rs`, the external product +
CMUX, merged first) and PR #13 (the full step 2 including this blind
rotation). PR #13 was rebased onto PR #10: its duplicate external
product was removed and `pbs.rs` now consumes the shared `rgsw`
implementation (identical phase contract; the blind-rotation tests
below pass against it). The measured figures in this section were
taken on the pre-rebase tree (4015165, workspace 35/35); the rebased
tree was re-verified on alien before merge — see the PR #13 merge
record. The step-2a increment additionally gates the external product
directly (mu = 1 identity, mu = 0 erase, X^7 rotation exact, CMUX
both ways, noise in the predicted band) in `rgsw.rs`'s own tests.

Code: `crates/umbra-core/src/pbs.rs`, plus one new primitive in
`rlwe.rs`: `encrypt_value_poly` (RLWE encryption of a raw polynomial
value, no delta scaling — the ring-layer analogue of Step 1's
`lwe_encrypt_value`; `encrypt_poly` is refactored onto it).

### RGSW and the external product

An RGSW ciphertext of a plaintext polynomial µ under ring secret s is,
for each gadget level j (same gadget as Step 1: B = 2^10, l = 3), a
pair of RLWE *value* encryptions:

- `row_val[j]`  encrypts µ·B^j
- `row_key[j]`  encrypts −µ·s·B^j

The external product of an RLWE ciphertext C = (A, B) with RGSW(µ)
decomposes both of C's polynomials coefficient-wise into gadget digit
polynomials (A = Σ_j A_j·B^j, B = Σ_j B_j·B^j, digits < B) and returns

    C ⊡ RGSW(µ) = Σ_j [ B_j ⊙ row_val[j] + A_j ⊙ row_key[j] ]

where ⊙ is plaintext-digit-polynomial × RLWE ciphertext. Its phase is
Σ_j B_j·µ·B^j + A_j·(−µ·s·B^j) = µ·(B − A·s) = µ·(phase of C): the
product encrypts µ·m_C under the same encoding. Predicted noise: each
⊙ term convolves a digit polynomial (E[d²] ≈ B²/3 ≈ 3.5e5, N = 1024
terms) with a fresh error polynomial (σ = 3.2), giving per-term std
≈ √(1024 · 3.5e5 · 10.24) ≈ 6.1e4; the product sums 2l = 6 terms →
**predicted external-product noise std ≈ 1.5e5**, against the q/4 ≈
2.5e8 budget. To be measured, not asserted.

### Blind rotation

Input: an LWE ciphertext at n = 512 under a ternary secret s, encoded
for PBS at **delta_in = q/4** (a padding-bit encoding: phase ≈ 0 for
bit 0, ≈ q/4 for bit 1 — the standard TFHE PBS input shape; the
repo's general-purpose LWE encoding stays delta = q/2, and the PBS
entry point takes its input via `lwe_encrypt_value` at q/4·bit).

1. **Modulus switching** q → 2N = 2048: ā_i = round(a_i·2048/q),
   b̄ = round(b·2048/q). The rotation exponent
   K = b̄ − Σ ā_i·s_i (mod 2N) then satisfies K ≈ 0 (bit 0) or
   K ≈ N/2 = 512 (bit 1), with a random-walk rounding error of
   std ≈ √(513/12) ≈ 6.5 positions.
2. **Accumulator**: a trivial RLWE ciphertext (a = 0, b = delta·T)
   encrypting the lookup table T at the *output* encoding delta = q/2,
   first rotated publicly by X^(−b̄).
3. **CMux chain**: the ternary secret is split as s_i = s_i⁺ − s_i⁻
   with s_i⁺, s_i⁻ ∈ {0, 1}; the bootstrapping key carries
   RGSW(s_i⁺) and RGSW(s_i⁻) under the ring secret for every i. The
   accumulator is pre-rotated by −b̄ and must reach total exponent
   −K = −b̄ + Σ ā_i·s_i, so for each i the s_i⁺ step is
   Acc ← Acc + (X^(+ā_i) − 1)·(Acc ⊡ RGSW(s_i⁺)) and the s_i⁻ step
   is the mirror with X^(−ā_i). When the RGSW plaintext is 0 the step
   adds only external-product noise; when it is 1 it rotates.
   *(First implementation had both directions flipped; the first
   alien run's gates caught it — see Measured. The half-ring LUT
   windows let one probe instance pass by luck, which is exactly why
   the seeded end-to-end test, not the probe, is the gate.)*
4. **Windowed LUT** (this is what absorbs the modulus-switch rounding
   error): T_j = f(1) for j ∈ [N/4, 3N/4), T_j = f(0) elsewhere.
   Extraction reads coefficient K mod N; the sign flip for K ≥ N is
   harmless here because the windows are symmetric and the extracted
   values are 0 or delta (and −delta ≡ delta + 1 mod q at odd q).
   Identity: f = (0, 1). NOT: f = (1, 0).
5. **Extract + key-switch**: sample extraction (ring → LWE at
   n = 1024) followed by Step 1's key switch back to n = 512, where
   `lwe_decrypt` reads the result at delta = q/2.

Predicted end-to-end noise: each CMux step adds ≈ √2 × the
external-product noise (the (X^k − 1) factor differences two rotated
copies); 1024 steps random-walk to ≈ √1024 · √2 · 1.5e5 ≈ **7e6**,
about 3% of the q/4 budget. Key-switch adds its measured ~5e4. The
chain should decode with a wide margin; the gates below check the
decryptions themselves, and a probe example reports the measured
final noise next to this prediction.

Scope honesty (unchanged): teaching parameters, prototype of the PBS
path — no security claim, no production PBS. Bootstrapping-key size
at these parameters: 512 × 2 RGSW × 6 RLWE ciphertexts ≈ 100 MB as
u64 vectors; stated, not hidden.

### Gates (must pass before Step 3)

- External product with RGSW(0), RGSW(1), RGSW(−1) and RGSW(X^k):
  decrypted product == µ·m_C coefficient-wise, noise inside budget.
- Blind rotation end to end (PBS entry → extract → key-switch →
  decrypt) for identity and NOT, both bit values.
- Full pre-existing workspace suite stays green on the exact tree.

### Measured (alien, exact tree 4715cf7, release probe + debug suite)

External product, µ = 1, 10 seeded trials (`u4_pbs_probe`):
noise is the ∞-norm over the message coefficients, as
`rlwe::noise_estimate` reports it.

```
external product (mu=1) noise: median 434909  max 547171  (budget 249561088)
```

Prediction vs measurement: predicted per-coefficient std ≈ 1.5e5;
the ∞-norm over 1024 coefficients runs ≈ 3–4× the std, so a median
∞-norm of 4.3e5 is the predicted shape. No tuning followed.

Full PBS chain (`u4_pbs_probe`, release, alien CPU — reference
numbers, not GPU numbers):

```
pbs keygen: ~0.99 s (BSK 1024 RGSW + KSK 3072 LWE ciphertexts)
pbs identity(0) -> 0, final noise 1218720 (0.4883% of q/4), wall ~1.40 s
pbs identity(1) -> 1, final noise  451239 (0.1808% of q/4), wall ~1.40 s
pbs NOT(0)      -> 1, final noise 2754009 (1.1035% of q/4), wall ~1.41 s
pbs NOT(1)      -> 0, final noise 4159271 (1.6666% of q/4), wall ~1.45 s
```

Predicted end-to-end noise was ≈ 7e6; measured final ∞-norm noise
0.45e6–4.2e6 — same order, on the conservative side, worst case
1.67% of the decoding budget. One CPU PBS at these parameters takes
~1.4 s, dominated by the 1024 external products of the CMux chain —
the cost Step 3's GPU path has to attack, with bootstrapping-key
traffic (the ~100 MB key above) as the stated suspect.

Gates (alien, exact tree): workspace suite **35 passed, 0 failed**
(umbra-core 31, umbra-cuda 3, umbra-midnight 1), including
`external_product_scalar_mu` (µ ∈ {0, 1, −1}),
`external_product_monomial_mu_rotates_the_message` (µ = X³),
`monomial_mul_matches_naive_product`, and
`blind_rotation_identity_and_not_end_to_end` (both lookups × both
bits, final noise asserted inside budget). Step 1's noise probe
re-run on the same tree reproduces its Step 1 figures exactly.

## Step 3 — GPU external product — pending
