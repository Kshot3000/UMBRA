# Offline tally replay — v2 commitment experiment

**Experimental, local only. Teaching parameters. Not a proof.** This is
the first executable slice of the trust direction discussed in draft
PR #58. It touches neither the historical U6 wire format nor the Compact
contract on Preview. It does not claim that threat-model commitments 5–7
have been implemented, or that the current release-remediation gates pass.

## What the operator can do

A separate verifier can open a frozen manifest, verify every committed
ciphertext in order, recompute the exact coefficient-wise modular sum
without a decryption key, and compare both the resulting ciphertext and
the proposed output digest. The job's context commits to the full
registered single-limb tally profile, opaque job ID, opaque key ID and
key epoch. SHA-256 is provided by the already locked `sha2` dependency;
the old FNV parameter ID and 64-bit placeholder commitment are not used
in this new format.

The operator must obtain the **expected manifest digest independently**
(e.g. a trusted job coordinator's record), not from the same untrusted
worker or files it supplied. The verifier refuses a different root
before reading the input files. This is an offline primitive for a
future challenge or operator inspection, not an on-chain adjudicator.

Run the public synthetic fixture and export a new directory:

```sh
cargo run --locked --release -p umbra-midnight --example tally_replay -- replay-fixture
```

The producer uses the existing CPU reference tally with five fixed
public values (76, 92, 41, 130, 58) and a fixed demo seed. It verifies the
ciphertext arithmetic and decrypts the fixture total to 397. The
optional directory must not already exist; it contains binary
ciphertexts and a manifest, not a private key or wallet seed.

On another process or machine, transfer only the fixture/bundle and
independently obtain the expected manifest digest and proposed output
digest. The two values for the fixed demo run are recorded below.
Verify:

```sh
cargo run --locked --release -p umbra-midnight --example tally_verify -- \
  replay-fixture \
  0d0c20ac4d668d954af17210e1053c39801d637c12ee231d6eca5fdc733cbd46 \
  91d045d0d4f4975d523554dc17d67988d8fd70c22f1f32bf3e99aac5807d00df
```

Success prints `offline-replay-not-a-proof`; failures exit nonzero.
The verifier never decrypts, signs, submits transactions or connects
to a chain. The same API can later power an operator console's
local verification panel.

## Canonical format (do not reinterpret as historical Preview bytes)

All integers are unsigned little-endian, digests are exactly 32 bytes.
Every hash uses SHA-256 with the literal ASCII prefix
`UMBRA/offline-tally-v2/`, the indicated domain suffix, then a NUL byte,
then the fields in the table. `H(domain, fields...)` denotes that
concatenation; fixed-size fields are not length-prefixed.

| Digest | Domain suffix | Fields in order |
|---|---|---|
| profile | `profile/rlwe-single-limb-ternary-boxmuller-v1` | u32 version, u32 N, u32 limb count (=1), u64 q, u64 primitive root (=3), u64 IEEE754 bits of sigma (=3.2), u64 tally divisor (=4096) |
| context | `context/add` | profile digest, 32-byte job ID, 32-byte key ID, u64 epoch |
| input | `input` | context digest, u32 index (zero-based), canonical ciphertext |
| manifest | `manifest` | context digest, u32 count, count input digests in order |
| output | `output` | manifest digest, canonical output ciphertext |
| body | `body` | profile digest, canonical ciphertext (used for duplicate-ciphertext detection inside the job) |

The closed registry supports v1 q=998244353 and v2 q=897581057 at
N=1024/2048/4096. It does not accept an arbitrary modulus or instantiate
an RNS encryption profile. A ciphertext is exactly 16*N bytes: N
u64 coefficients of polynomial a followed by N u64 coefficients of
polynomial b, each strictly less than q. No reduction or trailing bytes
are permitted by the decoder. The core adapter checks both polynomial
moduli and degrees. It cannot prove the ciphertext was honestly
encrypted under the context key.

Bundle layout:

- `manifest.bin`: ASCII `UMBRA-TALLY-REPLAY-V2` followed by NUL, u32
  profile version, u32 N, 32-byte job ID, 32-byte key ID, u64 epoch,
  u32 input count, ordered 32-byte input digests. Count is 1..255;
  no trailing bytes or unknown profile accepted. The manifest digest
  is defined above, **not** SHA-256 of the raw file.
- `input-000.bin`, `input-001.bin`, …: exact canonical ciphertexts.
- `output.bin`: exact canonical ciphertext. The proposed output digest
  and independently known expected manifest digest are passed separately
  to the verifier.

Both digests are context-bound and format-versioned; none equals or
replaces the historic U6 SHA-256 of legacy serialized bytes. Inputs
with the same ciphertext body are disallowed within the one manifest;
independently randomized encryptions of equal plaintext are allowed.
Cross-job deduplication, job authorization, key identity authentication,
freshness, and chain finality require additional protocol controls.

## Limits / integration gate

The replay verifies ciphertext addition only. It does not prove input
well-formedness as an encryption of an allowed bid, any plaintext or
aggregate range, correctness of decryption, key ownership, confidentiality,
availability of absent data, or proof of FHE execution on-chain.
`JobContext` binds a caller-provided key ID and epoch, not an authenticated
key or a rotation system. The fixed registry is a *teaching* profile,
not a production sampler or a modelled security upgrade. 255 is a
protocol count bound, not a bound on plaintext totals or decryption
failure probability.

Future work: review the v2 format and log the approved version; bind
the frozen manifest to a job-specific on-chain record, authorization,
and an available challenge window; use a real reviewed key identity
and a separate validity/decryption proof; consider a wider hash if the
security review requires it. Do not connect this experiment to Preview
without the independent review and deployment process. It does not
retroactively resolve any legacy worker or CUDA code concern.

## Local verification record

Base main: `6d8e1c0cf8a95cb2a30bfe5d89da5a959c7d11e6`.
Machine: Linux x86_64 CPU-only development environment, Rust 1.100.1
(20ddd0171 2026-11-25), no CUDA execution. No performance measurement or
security-level claim. Tests deliberately use public synthetic fixtures.

Validation commands:

```sh
cargo test --workspace --locked --release
python3 scripts/test_tally_replay.py
node scripts/test_website.cjs docs
```

Observed from the final code run:

- Workspace release tests: **66 passed, 0 failed** (core 46, CUDA
  crate's default/non-CUDA tests 3, legacy bridge 6, new replay
  integration tests 11). All six supported single-limb profile/degree
  combinations were cross-checked against actual core encrypted inputs,
  with the same decrypted public fixture total 397.
- Independent Python standard-library encoder: all six reference
  SHA-256 digests match the Rust interoperability vector.
- Separate-process CLI: **9 scenarios passed**, including refusal of
  a substituted manifest, wrong output digest, altered ciphertext,
  reordered inputs, missing input, trailing bytes and directory
  overwrite. The public fixture emitted the two digests shown above.
- Legacy U6 offline manifest regression: ran
  `cargo run --locked --release -p umbra-node --bin umbra-tally-live -- <new-manifest.json>`;
  all five original input SHA-256 digests, output digest, attestation
  digest and total 397 matched `u6-preview.md` exactly. No chain call.
- Website regression script: PASS (57 unique IDs, 84 anchor/asset
  references, local assets, auction cases, benchmark math, CSV exports,
  no default bid submission). No website files were changed.

Independent Windows/WSL acceptance (not performed here): on the exact
PR head run the same three commands, plus the existing CUDA-enabled
workspace gate on the designated machine if applicable. Compare the
fixture result and digests, refuse all negative scenarios, and check
that the legacy U6 manifest uses its original digest format. No
deployment, network transaction, credential, or real bid is needed.
