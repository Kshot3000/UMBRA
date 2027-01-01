# Contributing to UMBRA

UMBRA is a measured teaching-parameter prototype. Tests and evidence
are the acceptance boundary: a green CPU test run is not a CUDA
hardware verdict, a security certification, or proof of FHE evaluation.

## Local development checks

Install Rust with rustup, Python 3, and Node.js. The CI baseline is Rust
1.100.1, matching the recorded prototype toolchain. Use the exact
repository tree and locked Cargo dependencies for reported runs.

From the repository root:

```sh
rustup toolchain install 1.100.1 --profile minimal
cargo +1.100.1 check --workspace --all-targets --locked
cargo +1.100.1 test --workspace --locked
cargo +1.100.1 test --workspace --locked --release
rustup run 1.100.1 python scripts/test_local_product.py
node --check docs/lab-data.js
node --check docs/umbra.js
node scripts/test_website.cjs docs
node scripts/test_court_page.mjs
```

The commands for the Cardano contract are at the end of `docs/COURT.md`, and
those for `veil/`, which is a workspace of its own, at the end of `docs/VEIL.md`.

If the Python command is `python3` on the local machine, substitute
that name. The product gate invokes Cargo using the selected rustup
toolchain. It creates temporary files, runs the offline manifest
producer twice, and checks the five-input synthetic tally (397),
schema, expected backend and not-a-proof labels, and the internally
recomputable SHA-256 values. It also tests corrupted manifest cases
and checks determinism on the same host. The ciphertext SHA-256
fields are checked for format and consistency; the JSON does not
contain the ciphertext bodies, so the checker cannot independently
rehash them. It does not perform an external execution proof or
authenticate a deployment.

The prior Preview evidence is historical, tied to its original tree.
An intentional parameter-ID or serialization change must be reviewed
and documented rather than rewriting historical deployment digests.
The local gate allows a changed parameter ID provided all current
fixture metadata agree. A deliberate manifest-schema change requires
an explicit update of the checker.

## GitHub Actions

`.github/workflows/cpu-correctness.yml` is a CPU-only regression
workflow for PRs targeting main, pushes to main, and manual runs:

- Linux debug and release workspace tests, with all workspace targets
  compiled under the locked dependency graph.
- Native Windows release workspace checks and tests.
- Local synthetic product gate on both release jobs.
- Static website syntax and regression tests.

There are no deployment steps, write permissions, wallet credentials,
proof-server calls, or CUDA feature flags. Debug mode helps catch
arithmetic failures; release mode catches gates accidentally compiled
out of optimized builds. Hosted CI results do not replace manual GPU
tests. Tests for separately built console applications and Compact
contracts require their own appropriate toolchains and acceptance gates.

## Evidence, hardware, and review

1. Keep each change small and identify the exact base/head or tree.
2. Record the actual commands, test counts, backend, machine and
   toolchain in the PR. Report failures and skips as such.
3. For CUDA work, run the designated independent alien/WSL hardware
   acceptance on the exact proposed tree, with CPU-oracle correctness
   before timing. A CPU fallback must be explicitly labelled, never
   reported as GPU execution.
4. Every performance number needs its own evidence record under
   `docs/evidence/`, with its units, conditions and raw logs as
   applicable. Derived estimates must be labelled; do not compare
   incompatible machines or clock definitions. The hosted CI suite
   is not a benchmark.
5. Preserve teaching-parameter labels, the attestation-not-a-proof
   boundary, and the published threat-model limits. Do not claim
   threshold decryption, a cryptographic commitment protocol, key
   expiry, or mainnet readiness from passing tests.
6. Do not commit secrets, wallet seeds, private keys, or real user
   ciphertexts. Only public synthetic fixtures belong in this repo.
7. Independent review and the relevant real-machine gate must cover
   the final tree before merge or public release claims. A new code
   change invalidates an earlier exact-tree acceptance.

See [the roadmap](docs/ROADMAP.md), [the threat model](docs/LATTICE_THREAT_MODEL.md),
and [the website evidence policy](docs/WEBSITE.md) for project-specific context.
