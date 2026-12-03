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

## Step 2 — external product + blind rotation (CPU) — IN PROGRESS

Branch `claude/u4-external-product`. Step 2a (this increment): the
RGSW external product + CMUX in `crates/umbra-core/src/rgsw.rs`,
built on a new `encrypt_raw_poly` primitive in rlwe.rs (raw-value
encryption, no delta scaling — `encrypt_poly` is now that primitive at
delta·m, mirroring step 1's LWE refactor). Construction and the noise
prediction (infinity norm in the low 1e5 range vs the q/4 budget) are
stated in the module docs before measurement. Gates: external product
with mu = 1 (identity) and mu = 0 (erase), mu = X^7 rotation landing
exactly, CMUX selecting both ways, noise inside the predicted band.
Step 2b follows: the blind-rotation test-vector prototype (identity /
NOT on one bit through extract → blind rotate → extract → key-switch
→ decrypt).

## Step 3 — GPU external product — pending
